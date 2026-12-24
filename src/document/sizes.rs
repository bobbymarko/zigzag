//! One design at several sizes (File › Export › Export Sizes…): what a seller of
//! embroidery files puts in a listing, a file for each hoop a buyer may
//! have. A machine that scales a file moves the stitches it has apart or
//! together, so a design is digitized again for each size instead: here,
//! the artwork is scaled to fill each hoop (as Fit to Hoop does) and
//! planned at that size, at the spacing, underlay and stitch lengths its
//! settings ask for.
//!
//! What each size will be like is worked out from one look at the design
//! (see [`Measure`]), quick enough to show as hoops are ticked. The files
//! are made on the computer's cores, a size on each, and written together
//! as one `.zip` with a README that lists them.

use super::personalise::{panic_message, smallest_letter_mm, spread, LEGIBLE_MM};
use super::{Document, format_hoop};
use crate::design::{Design, PlanCache};
use crate::formats::{bundle, worksheet::WorksheetInfo};
use crate::geom::{Bounds, P, affine_mul, scale_about, translation};
use crate::hoop::{Hoop, HoopShape};
use crate::params::Kind;
use crate::svg::Geometry;
use anyhow::{Result, anyhow, bail, ensure};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

/// Room left between the design and the edge of the hoop's sewing field,
/// mm: Fit to Hoop's.
pub const MARGIN_MM: f64 = 2.0;

/// A size this near the design's own (as a scale) is the design's own.
const SAME: f64 = 0.005;

/// How many times a size is planned at most, to have its stitches inside
/// the hoop: they reach a little past the artwork (pull compensation, a
/// border's width), nearly always by less than [`MARGIN_MM`].
const PLANS: usize = 3;

/// Something about a size to look at before it's sold or sewn. The files
/// are written all the same.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Warning {
    /// Its smallest letters are this tall, under [`LEGIBLE_MM`].
    SmallLetters { mm: f64 },
    /// This many objects have stitches of their own (from a machine file,
    /// or edited by hand), which are spread out or squeezed to the size.
    KeptStitches(usize),
    /// A format that could not hold this size's stitches or color blocks.
    OmittedFormat(&'static str),
}

impl Warning {
    /// In a line, in English (the studio says it in its language).
    pub fn message(&self) -> String {
        match self {
            Warning::OmittedFormat(ext) => format!("Skipped {}. See README.txt for format limits.", ext.to_uppercase()),
            Warning::SmallLetters { mm } => {
                format!("letters {mm:.1} mm tall, under the {LEGIBLE_MM:.0} mm that reads well")
            }
            Warning::KeptStitches(n) => format!(
                "{n} object{} kept stitches of {} own, stretched to this size",
                if *n == 1 { "" } else { "s" },
                if *n == 1 { "its" } else { "their" }
            ),
        }
    }
}

/// What a design will be at one hoop's size.
#[derive(Clone, Debug, PartialEq)]
pub struct Fit {
    pub hoop: Hoop,
    /// Of the design's own size (1 = as it is).
    pub scale: f64,
    pub width_mm: f64,
    pub height_mm: f64,
    pub warnings: Vec<Warning>,
}

impl Fit {
    fn shape_label(&self) -> String {
        match self.hoop.shape {
            HoopShape::Rect => String::new(),
            HoopShape::Rounded { radius } => format!(" rounded (R{radius} mm)"),
            shape => format!(" {}", shape.id()),
        }
    }
}

/// What a design's sizes are worked out from: measured once, however many
/// hoops are asked about.
#[derive(Clone, Debug)]
pub struct Measure {
    /// The artwork that's sewn, by how far its stitches reach past it
    /// whatever its size (a satin's width, when it's been set, is that many
    /// millimeters on a design twice as big too). A line's own width is in
    /// the bounds: it grows with the artwork.
    parts: Vec<MeasuredPart>,
    /// The document's own size keeps its sewing field. Other entries are
    /// rectangular sizes. Only a curved field needs the artwork's outline.
    current: Hoop,
    letter_mm: Option<f64>,
    kept: usize,
}

#[derive(Clone, Debug)]
struct MeasuredPart {
    bounds: Bounds,
    outline: Vec<(f64, f64)>,
    growing: f64,
    fixed: f64,
}

impl Measure {
    fn hoop(&self, size: (f64, f64)) -> Hoop {
        if crate::machine::profile::same_hoop(size, self.current.size()) {
            self.current
        } else {
            Hoop::rect(size.0, size.1)
        }
    }

    /// The design in this hoop (mm), as big as it goes. `None` with
    /// nothing to sew, or a hoop with no room in it.
    pub fn fit(&self, hoop_mm: (f64, f64)) -> Option<Fit> {
        let hoop = self.hoop(hoop_mm);
        let room = |mm: f64| (mm - 2.0 * MARGIN_MM) * 10.0;
        let fits = |scale: f64| {
            let b = self.extent(scale);
            if b.width() > room(hoop.w) || b.height() > room(hoop.h) {
                return false;
            }
            let center = b.center();
            hoop.shape == HoopShape::Rect || self.parts.iter().all(|part| {
                let margin = MARGIN_MM + (part.growing * scale + part.fixed) / 10.0;
                part.outline.iter().all(|&(x, y)| {
                    hoop.clearance((x * scale - center.x) / 10.0, (y * scale - center.y) / 10.0) >= margin
                })
            })
        };
        let whole = self.extent(1.0);
        // (A single point has no size to scale.)
        if whole.is_empty() || whole.width().max(whole.height()) < 1e-6 || !fits(0.0) {
            return None;
        }
        // As big as goes: twice as big until it doesn't, then halfway
        // between what does and what doesn't.
        let (mut low, mut high) = (0.0, 1.0);
        while fits(high) {
            (low, high) = (high, high * 2.0);
            if high > 1e6 {
                return None;
            }
        }
        for _ in 0..50 {
            let mid = (low + high) / 2.0;
            if fits(mid) { low = mid } else { high = mid }
        }
        (low > 1e-6).then(|| self.at(low, hoop))
    }

    /// Where the design's stitches reach with its artwork at this scale
    /// (about the artwork's own origin).
    fn extent(&self, scale: f64) -> Bounds {
        let mut all = Bounds::empty();
        for part in &self.parts {
            let reach = P::new(part.fixed, part.fixed);
            all.add(part.bounds.min * scale - reach);
            all.add(part.bounds.max * scale + reach);
        }
        all
    }

    fn at(&self, scale: f64, hoop: Hoop) -> Fit {
        let mut warnings = Vec::new();
        if let Some(mm) = self.letter_mm.map(|l| l * scale).filter(|l| *l < LEGIBLE_MM - 0.05) {
            warnings.push(Warning::SmallLetters { mm });
        }
        if self.kept > 0 && (scale - 1.0).abs() > SAME {
            warnings.push(Warning::KeptStitches(self.kept));
        }
        let b = self.extent(scale);
        Fit {
            hoop,
            scale,
            width_mm: b.width() / 10.0,
            height_mm: b.height() / 10.0,
            warnings,
        }
    }
}

impl Document {
    /// See [`Measure`].
    pub fn measure_for_sizes(&self) -> Measure {
        let current = self.settings.hoop();
        let mut parts = std::collections::BTreeMap::new();
        let mut kept = std::collections::HashSet::new();
        for s in &self.shapes {
            if s.params.kind == Some(Kind::Skip) || s.params.hidden() {
                continue;
            }
            let b = crate::svg::shapes_bounds(std::slice::from_ref(s));
            if b.is_empty() {
                continue;
            }
            // Runs and manual stitches follow their centerline. Their SVG
            // stroke is only for display and can be arbitrarily wide.
            let reach = match s.params.kind {
                Some(Kind::Run | Kind::Manual) => 0.0,
                _ => crate::design::line_reach(s),
            };
            let grows = match &s.geometry {
                Geometry::Stroke { width, .. } if s.params.kind != Some(Kind::Satin) => reach <= width / 2.0 + 1e-9,
                Geometry::Stroke { .. } => s.params.width.is_none(),
                Geometry::Fill { .. } => false,
            };
            let (own, held) = if grows { (reach, 0.0) } else { (0.0, reach) };
            // Group shapes that scale alike. For a rectangular hoop the
            // growing reach is already included in the bounds.
            let growing = if current.shape == HoopShape::Rect { 0.0 } else { own };
            let part = parts.entry((growing.to_bits(), held.to_bits())).or_insert_with(|| MeasuredPart {
                bounds: Bounds::empty(),
                outline: Vec::new(),
                growing,
                fixed: held,
            });
            part.bounds.add(b.min - P::new(own, own));
            part.bounds.add(b.max + P::new(own, own));
            if current.shape != HoopShape::Rect {
                part.outline.extend(s.geometry.points().map(|p| (p.x, p.y)));
            }
            if s.stitches.is_some() || s.params.kind == Some(Kind::Manual) {
                kept.insert(s.id.as_str());
            }
        }
        let letter_mm = self
            .text_objects()
            .into_iter()
            .filter(|&i| !self.shapes[i].params.hidden())
            .filter_map(|i| {
                let id = &self.shapes[i].id;
                let parts: Vec<_> = self.shapes.iter().filter(|s| s.id == *id).cloned().collect();
                smallest_letter_mm(&parts)
            })
            .reduce(f64::min);
        let parts = parts.into_values().map(|mut part| {
            part.outline = crate::hoop::hull(part.outline);
            part
        }).collect();
        Measure { parts, current, letter_mm, kept: kept.len() }
    }

    /// A copy of this document scaled by `scale` and centered in a hoop of
    /// this size.
    fn at_scale(&self, m: &Measure, scale: f64, hoop: Hoop) -> Result<Document> {
        let mut doc = self.clone();
        if hoop != m.current {
            doc.settings.set_hoop(hoop, None);
        }
        let all: Vec<usize> = (0..doc.shapes.len()).collect();
        let to = affine_mul(
            translation(P::default() - m.extent(scale).center()),
            scale_about(P::default(), scale, scale),
        );
        doc.transform(&all, to)?;
        Ok(doc)
    }

    /// This document made to fill a hoop, and its stitches at that size.
    /// Where they'd reach past the hoop's sewing field it's made a little
    /// smaller.
    pub fn at_hoop(&self, hoop_mm: (f64, f64), cache: &mut PlanCache) -> Result<(Document, Design, Fit)> {
        self.at_measured_hoop(&self.measure_for_sizes(), hoop_mm, cache)
    }

    fn at_measured_hoop(&self, m: &Measure, hoop_mm: (f64, f64), cache: &mut PlanCache) -> Result<(Document, Design, Fit)> {
        let fit = m
            .fit(hoop_mm)
            .ok_or_else(|| anyhow!("there's nothing to fit in the hoop"))?;
        let hoop = fit.hoop;
        let mut scale = fit.scale;
        for left in (0..PLANS).rev() {
            let doc = self.at_scale(m, scale, hoop)?;
            let design = crate::design::plan_cached(&doc.name, &doc.shapes, &doc.plan_options(), cache);
            let b = design.bounds();
            ensure!(!design.blocks.is_empty() && !b.is_empty(), "nothing to sew");
            let past = if hoop.shape == HoopShape::Rect {
                (b.max.x.max(-b.min.x) / (hoop.w * 5.0)).max(b.max.y.max(-b.min.y) / (hoop.h * 5.0))
            } else {
                // Check both the plan in place and the written stitches, including
                // locks. A format may split a long stitch anywhere along it, then
                // round each coordinate by at most 0.05 mm. Leave room for that.
                use crate::formats::{StreamOptions, commands, sewn_hull_mm};
                let stream = StreamOptions::new(&doc.settings.export_options(), f64::INFINITY);
                let written = sewn_hull_mm(&commands(&design, &stream));
                let plan_room = hoop.room_over(&design.reach_in(&hoop));
                let file_room = hoop.room_over(&written).min(hoop.room_over(&crate::hoop::centred(&written)));
                let room = plan_room.min(file_room - 0.08);
                1.0 - room / (hoop.w.min(hoop.h) / 2.0)
            };
            if past <= 1.0 {
                let mut fit = m.at(scale, hoop);
                (fit.width_mm, fit.height_mm) = (b.width() / 10.0, b.height() / 10.0);
                return Ok((doc, design, fit));
            }
            if left > 0 {
                scale *= 0.995 / past;
            }
        }
        bail!("its stitches reach past the hoop")
    }
}

/// Hoops (mm), smallest first, each once.
pub fn tidy_hoops(hoops: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let mut out: Vec<(f64, f64)> = Vec::new();
    for &h in hoops {
        if !out.iter().any(|&o| crate::machine::profile::same_hoop(o, h)) {
            out.push(h);
        }
    }
    out.sort_by(|a, b| (a.0 * a.1).total_cmp(&(b.0 * b.1)).then(a.0.total_cmp(&b.0)));
    out
}

/// The files' name for a size, without the extension: the design's and
/// the hoop's (`Rose_130x180`), in the letters, numbers, `-` and `_` that
/// Brother machines list.
pub fn size_stem(name: &str, hoop_mm: (f64, f64)) -> String {
    let name = if name.trim().is_empty() { "design" } else { name };
    format!("{}_{}", super::personalise::file_stem(name), format_hoop(hoop_mm).replace('.', "-"))
}

/// How the sizes are written.
#[derive(Clone, Debug, Default)]
pub struct Batch {
    /// A machine format's extension (`pes`, `dst`, …), or every format,
    /// each size in a folder of its own.
    pub format: Option<String>,
    /// A worksheet for each size, from this (its hoop is each size's).
    pub worksheet: Option<WorksheetInfo>,
}

/// What became of one size.
#[derive(Clone, Debug)]
pub struct Outcome {
    pub hoop_mm: (f64, f64),
    pub stitches: usize,
    pub colors: usize,
    pub fit: Option<Fit>,
    /// Its files, by their names in the zip.
    pub files: Vec<(String, Vec<u8>)>,
    /// Why there are none.
    pub error: Option<String>,
}

impl Outcome {
    /// What became of it, without its files (which can be megabytes).
    pub fn said(&self) -> Outcome {
        Outcome {
            hoop_mm: self.hoop_mm,
            stitches: self.stitches,
            colors: self.colors,
            fit: self.fit.clone(),
            files: Vec::new(),
            error: self.error.clone(),
        }
    }
}

/// Make the files for each hoop, on all the cores. `done` hears of each as
/// it's finished, from whichever thread did it; `stop` ends it early
/// (sizes not started yet come back `None`).
pub fn make_sizes(
    doc: &Document,
    hoops: &[(f64, f64)],
    batch: &Batch,
    stop: &AtomicBool,
    done: &(dyn Fn(usize, &Outcome) + Sync),
) -> Vec<Option<Outcome>> {
    let opts = doc.settings.export_options();
    let measure = std::sync::OnceLock::new();
    let one = |i: usize, cache: &mut PlanCache| -> Outcome {
        let hoop_mm = hoops[i];
        let mut out = Outcome { hoop_mm, stitches: 0, colors: 0, fit: None, files: Vec::new(), error: None };
        let r = crate::design::caught(|| -> Result<()> {
            let m = measure.get_or_init(|| doc.measure_for_sizes());
            let (sized, design, fit) = doc.at_measured_hoop(m, hoop_mm, cache)?;
            let fit = out.fit.insert(fit);
            out.stitches = design.stitch_count();
            out.colors = design.blocks.len();
            let stem = size_stem(&doc.name, hoop_mm);
            let page = batch
                .worksheet
                .as_ref()
                .map(|info| {
                    let mut info = info.clone();
                    let size = format!(
                        "{} × {} mm{}",
                        crate::params::fmt_num(hoop_mm.0),
                        crate::params::fmt_num(hoop_mm.1),
                        fit.shape_label()
                    );
                    info.hoop = Some((size, hoop_mm.0, hoop_mm.1));
                    info.names = sized.object_names();
                    crate::formats::worksheet::html(&design, &info)
                })
                .transpose()?;
            match &batch.format {
                Some(ext) => {
                    let bytes = crate::formats::write_format_with(&design, ext, &opts)?;
                    out.files.push((format!("{stem}.{ext}"), bytes));
                    for (e, b) in crate::formats::companions(&design, ext) {
                        out.files.push((format!("{stem}.{e}"), b));
                    }
                    if let Some(html) = page {
                        out.files.push((bundle::worksheet_name(&stem), html.into_bytes()));
                    }
                }
                None => {
                    let extras = bundle::Extras { worksheet_html: page, preview_png: None };
                    let files = bundle::files(&design, &stem, &opts, extras)?;
                    let present = bundle::formats_in(&files);
                    if let Some(fit) = &mut out.fit {
                        for ext in bundle::FORMATS {
                            if !present.contains(&ext) {
                                fit.warnings.push(Warning::OmittedFormat(ext));
                            }
                        }
                    }
                    for (name, bytes) in files {
                        out.files.push((format!("{stem}/{name}"), bytes));
                    }
                }
            }
            Ok(())
        });
        match r {
            Ok(Ok(())) => {}
            Ok(Err(e)) => out.error = Some(format!("{e:#}")),
            Err(e) => out.error = Some(panic_message(&e)),
        }
        if out.error.is_some() {
            out.files.clear();
        }
        out
    };
    spread(hoops.len(), stop, one, done)
}

/// Put the sizes that were made in one zip at `path`, with a README. How
/// many sizes are in it. Nothing is written when none were made.
pub fn write_zip(path: &Path, name: &str, made: Vec<Outcome>) -> Result<usize> {
    ensure!(bundle::is_zip(path), "{} must end in .zip", path.display());
    let made: Vec<Outcome> = made.into_iter().filter(|o| o.error.is_none()).collect();
    ensure!(!made.is_empty(), "none of the sizes could be made");
    let mut files = vec![("README.txt".to_string(), readme(name, &made).into_bytes())];
    let n = made.len();
    files.extend(made.into_iter().flat_map(|o| o.files));
    bundle::write(path, &files)?;
    Ok(n)
}

/// [`make_sizes`] and [`write_zip`] in one: the sizes, without their files'
/// bytes. Stopped early, it writes nothing (part of a listing's sizes,
/// looking like all of them, is worse than none).
pub fn export_sizes(
    doc: &Document,
    hoops: &[(f64, f64)],
    batch: &Batch,
    path: &Path,
    stop: &AtomicBool,
    done: &(dyn Fn(usize, &Outcome) + Sync),
) -> Result<Vec<Outcome>> {
    ensure!(!hoops.is_empty(), "no hoops to size the design for");
    ensure!(bundle::is_zip(path), "{} must end in .zip", path.display());
    let made: Vec<Outcome> = make_sizes(doc, hoops, batch, stop, done).into_iter().flatten().collect();
    if stop.load(Ordering::Relaxed) || made.len() < hoops.len() {
        bail!("stopped");
    }
    let said: Vec<Outcome> = made.iter().map(Outcome::said).collect();
    if made.iter().all(|o| o.error.is_some()) {
        return Ok(said);
    }
    write_zip(path, &doc.name, made)?;
    Ok(said)
}

/// What's in the zip: each hoop, the design's size in it and its file.
fn readme(name: &str, made: &[Outcome]) -> String {
    let name = if name.trim().is_empty() { "design" } else { name.trim() };
    let title = format!("{name}: machine embroidery files in {} size{}", made.len(), if made.len() == 1 { "" } else { "s" });
    let mut s = format!("{title}\n{}\n\n", "=".repeat(title.chars().count()));
    s += "Use the file for your hoop. The stitches were worked out for each size,\n\
          so there's no need to resize the design on the machine.\n\n";
    let rows: Vec<[String; 4]> = made
        .iter()
        .map(|o| {
            let shape = o.fit.as_ref().map(Fit::shape_label).unwrap_or_default();
            let hoop = format!("{} mm{shape} hoop", format_hoop(o.hoop_mm).replace('x', " x "));
            let size = o.fit.as_ref().map_or(String::new(), |f| format!("{:.0} x {:.0} mm", f.width_mm, f.height_mm));
            let first = o.files.first().map_or("", |f| f.0.as_str());
            let file = first.split_once('/').map_or(first.to_string(), |(folder, _)| format!("{folder}/"));
            [hoop, size, format!("{} stitches", o.stitches), file]
        })
        .collect();
    let wide = |k: usize| rows.iter().map(|r| r[k].chars().count()).max().unwrap_or(0);
    let widths = [wide(0), wide(1), wide(2)];
    for r in &rows {
        s += "  ";
        for (cell, w) in r.iter().zip(widths) {
            s += &format!("{cell:<w$}   ");
        }
        s += &format!("{}\n", r[3]);
    }
    if made.iter().any(|o| o.files.iter().any(|f| f.0.contains('/'))) {
        s += "\nEach folder's README lists the files and the machines that read them.\n";
        for o in made {
            let missing = bundle::omitted(&bundle::formats_in(&o.files));
            if !missing.is_empty() {
                s += &format!("{} mm hoop omits {missing}. See its README for format limits.\n", format_hoop(o.hoop_mm));
            }
        }
    }
    s += "\nMade with ZigZag, free embroidery digitizing: https://zigzag.diy\n";
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOOPS: [(f64, f64); 3] = [(100.0, 100.0), (130.0, 180.0), (200.0, 200.0)];

    fn doc(body: &str) -> Document {
        let svg = format!(
            "<svg xmlns='http://www.w3.org/2000/svg' width='80mm' height='80mm' viewBox='0 0 80 80'>{body}</svg>"
        );
        let d = Document::from_svg(&svg, "Rose Bud", None).unwrap();
        d
    }

    fn patch() -> Document {
        doc("<rect x='20' y='25' width='40' height='30' fill='#c81e3c'/><circle cx='40' cy='40' r='8' fill='#1e7838'/>")
    }

    fn made(d: &Document, batch: &Batch) -> Vec<Outcome> {
        make_sizes(d, &HOOPS, batch, &AtomicBool::new(false), &|_, _| {}).into_iter().flatten().collect()
    }

    #[test]
    fn the_current_size_keeps_its_round_field_in_preview_and_export() {
        let hoop = Hoop::new(90.0, 90.0, HoopShape::Round);
        for (body, width) in [
            ("<rect x='30' y='30' width='20' height='20'/>", 86.0 / 2.0_f64.sqrt()),
            ("<circle cx='40' cy='40' r='10'/>", 86.0),
        ] {
            let mut d = doc(body);
            d.settings.set_hoop(hoop, None);
            let measure = d.measure_for_sizes();
            let preview = measure.fit(hoop.size()).unwrap();
            assert!((preview.width_mm - width).abs() < 0.1, "{preview:?}");
            assert_eq!(measure.fit((100., 100.)).unwrap().hoop, Hoop::rect(100., 100.));
            let (sized, design, fit) = d.at_hoop(hoop.size(), &mut PlanCache::default()).unwrap();
            assert_eq!(sized.settings.hoop(), hoop);
            assert!((fit.width_mm - width).abs() < 1.0, "{fit:?}");
            assert!(hoop.room_over(&design.reach_in(&hoop)) >= 0.0);
            crate::formats::write_format_checked(&design, "pes", &sized.settings.export_options(), |cmds| {
                assert!(hoop.holds(&crate::formats::sewn_hull_mm(cmds), 0.0, false));
                Ok(())
            }).unwrap();
        }
    }

    /// Every size fills its hoop to the margin, and none goes past it.
    #[test]
    fn each_size_fills_its_hoop() {
        let d = patch();
        for hoop in HOOPS {
            let (sized, design, fit) = d.at_hoop(hoop, &mut PlanCache::default()).unwrap();
            assert_eq!(sized.settings.hoop, hoop);
            let b = design.bounds();
            assert!(b.max.x <= hoop.0 * 5.0 && -b.min.x <= hoop.0 * 5.0, "{hoop:?}: {b:?}");
            assert!(b.max.y <= hoop.1 * 5.0 && -b.min.y <= hoop.1 * 5.0, "{hoop:?}: {b:?}");
            // (40 × 30: the width is what fills each of these.)
            assert!((fit.width_mm - (hoop.0 - 4.0)).abs() < 2.0, "{hoop:?}: {fit:?}");
        }
    }

    /// A satin border set 3 mm wide is 3 mm wide at every size, and the
    /// design still fills the hoop: the window's size for it is the file's.
    #[test]
    fn a_width_that_is_set_stays_as_the_design_grows() {
        let mut d = doc("<path d='M20 40 L60 40 L40 60 Z' fill='none' stroke='#c81e3c' stroke-width='3'/>");
        d.shapes[0].params.kind = Some(Kind::Satin);
        for width in [None, Some(3.0)] {
            d.shapes[0].params.width = width;
            let said = d.measure_for_sizes().fit((200.0, 200.0)).unwrap();
            assert!((said.width_mm.max(said.height_mm) - 196.0).abs() < 0.01, "{said:?}");
            // (A line 3 mm wide in the artwork is much wider by now.)
            let across = 40.0 * said.scale;
            let line = if width.is_some() { 3.0 } else { 3.0 * said.scale };
            assert!((said.width_mm - across - line).abs() < 0.01, "{said:?}");
        }
    }

    /// A bigger size has more stitches, no further apart: they grow with
    /// its area, where a file scaled up keeps the number it had.
    #[test]
    fn stitches_are_worked_out_for_each_size() {
        let out = made(&patch(), &Batch { format: Some("dst".into()), worksheet: None });
        let (small, big) = (&out[0], &out[2]);
        let area = |o: &Outcome| o.fit.as_ref().map(|f| f.width_mm * f.height_mm).unwrap();
        let grew = big.stitches as f64 / small.stitches as f64;
        let bigger = area(big) / area(small);
        assert!(grew > 0.7 * bigger, "{grew} times the stitches over {bigger} times the cloth");
    }

    #[test]
    fn letters_too_small_and_stitches_of_their_own_are_said() {
        let m = Measure {
            current: Hoop::rect(100., 100.),
            parts: vec![MeasuredPart {
                bounds: Bounds { min: P::new(-500.0, -500.0), max: P::new(500.0, 500.0) },
                outline: Vec::new(),
                growing: 0.0,
                fixed: 0.0,
            }],
            letter_mm: Some(8.0),
            kept: 2,
        };
        assert_eq!(
            m.fit((54.0, 54.0)).unwrap().warnings,
            [Warning::SmallLetters { mm: 4.0 }, Warning::KeptStitches(2)]
        );
        // At the design's own size its stitches are as they were made.
        assert_eq!(m.fit((104.0, 104.0)).unwrap().warnings, []);
        assert!(m.fit((3.0, 100.0)).is_none(), "no room");
    }

    #[test]
    fn an_empty_design_says_so() {
        let d = doc("");
        assert!(d.measure_for_sizes().fit((100.0, 100.0)).is_none());
        let out = made(&d, &Batch::default());
        assert!(out.iter().all(|o| o.error.is_some() && o.files.is_empty()));
    }

    #[test]
    fn hoops_come_smallest_first_and_once() {
        assert_eq!(
            tidy_hoops(&[(200.0, 200.0), (100.0, 100.0), (200.0, 200.0), (130.0, 180.0)]),
            [(100.0, 100.0), (130.0, 180.0), (200.0, 200.0)]
        );
    }

    #[test]
    fn files_are_named_for_the_design_and_the_hoop() {
        assert_eq!(size_stem("Rose Bud", (130.0, 180.0)), "Rose_Bud_130x180");
        assert_eq!(size_stem("Rosé", (127.5, 60.0)), "Rose_127-5x60");
        assert_eq!(size_stem("  ", (100.0, 100.0)), "design_100x100");
    }

    #[test]
    fn one_zip_holds_every_size() {
        let dir = std::env::temp_dir().join(format!("zigzag-sizes-{}", std::process::id()));
        let path = dir.join("Rose.zip");
        let stop = AtomicBool::new(false);
        let one = Batch { format: Some("exp".into()), worksheet: None };
        let said = export_sizes(&patch(), &HOOPS, &one, &path, &stop, &|_, _| {}).unwrap();
        assert!(said.iter().all(|o| o.error.is_none()), "{said:?}");
        let zip = std::fs::read(&path).unwrap();
        let has = |n: &str| zip.windows(n.len()).any(|w| w == n.as_bytes());
        for n in ["README.txt", "Rose_Bud_100x100.exp", "Rose_Bud_100x100.inf", "Rose_Bud_130x180.exp", "Rose_Bud_200x200.exp"] {
            assert!(has(n), "{n}");
        }
        // Every format: a folder for each size.
        export_sizes(&patch(), &HOOPS[..1], &Batch::default(), &path, &stop, &|_, _| {}).unwrap();
        let zip = std::fs::read(&path).unwrap();
        let has = |n: &str| zip.windows(n.len()).any(|w| w == n.as_bytes());
        for n in ["Rose_Bud_100x100/Rose_Bud_100x100.pes", "Rose_Bud_100x100/Rose_Bud_100x100.vp3", "Rose_Bud_100x100/README.txt"] {
            assert!(has(n), "{n}");
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Stopped, it leaves what was at the path alone.
    #[test]
    fn stopped_early_it_writes_nothing() {
        let path = std::env::temp_dir().join(format!("zigzag-sizes-stop-{}.zip", std::process::id()));
        let r = export_sizes(&patch(), &HOOPS, &Batch::default(), &path, &AtomicBool::new(true), &|_, _| {});
        assert!(r.is_err() && !path.exists());
    }

    #[test]
    fn running_stitch_size_is_independent_of_svg_stroke_width() {
        let d = doc("<path id='a_run' fill='none' stroke='red' stroke-width='20' d='M10 20H50'/>");
        let predicted = d.measure_for_sizes().fit(HOOPS[0]).unwrap();
        let (_, _, actual) = d.at_hoop(HOOPS[0], &mut PlanCache::default()).unwrap();
        assert!((actual.width_mm - 96.0).abs() < 0.01);
        assert!((predicted.width_mm - actual.width_mm).abs() < 0.01);
    }

    #[test]
    fn a_size_reports_formats_that_cannot_hold_all_its_stops() {
        let paths: String = (0..257).map(|i| {
            format!("<path id='l{i}_run_stop_keep=1' fill='none' stroke='red' d='M0 {}h40'/>", i as f64 * 0.25)
        }).collect();
        let out = make_sizes(&doc(&paths), &HOOPS[..1], &Batch::default(), &AtomicBool::new(false), &|_, _| {});
        let o = out.into_iter().next().unwrap().unwrap();
        assert_eq!(o.error, None);
        let warnings = o.said().fit.unwrap().warnings;
        for ext in ["pec", "pes", "vp3"] {
            assert!(warnings.contains(&Warning::OmittedFormat(ext)), "{warnings:?}");
        }
        assert!(readme("Rose", &[o]).contains("100x100 mm hoop omits PES, VP3, PEC"));
    }

    #[test]
    fn the_readme_lists_each_size() {
        let mut d = patch();
        d.settings.set_hoop(Hoop::new(100., 100., HoopShape::Round), None);
        let out = made(&d, &Batch { format: Some("pes".into()), worksheet: None });
        let text = readme("Rose Bud", &out);
        assert!(text.contains("100 x 100 mm round hoop"), "{text}");
        for o in &out {
            let row = text.lines().find(|l| l.contains(&o.files[0].0)).expect("a row for it");
            assert!(row.contains(&format!("{} stitches", o.stitches)), "{row}");
        }
        assert!(text.contains("130 x 180 mm hoop"), "{text}");
    }
}

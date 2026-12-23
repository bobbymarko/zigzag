//! Distort & Transform effects (`crate::distort`) kept live with the paths
//! they distort, as rounded corners are (`paths.rs`): the element's path
//! data is what the effect draws, and beside it the element keeps the
//! effect and the outline it was drawn from. For as long as the path data
//! is still what those two draw, the effect can be changed or taken off
//! again; a path edited any other way is simply the path it now is.
//!
//! One effect an element. In VectorCraft and Illustrator an object carries
//! a list of them; here applying another replaces the one that's there.

use super::{Document, xml_escape};
use crate::bezier::{self, BezPath};
use crate::distort::{Effect, MAX_ANCHORS};
use crate::geom::{Affine, Bounds, IDENTITY, P, affine_inv};
use anyhow::{Context, Result, anyhow, bail};
use std::collections::{HashMap, HashSet};

/// Where a distorted path keeps its effect: `effect;frame;box;outline`.
///
/// - The effect, as [`Effect::text`] writes it.
/// - The frame, `a b c d`: the matrix from the element's coordinates to
///   those the effect works in, which are the design's as it was when the
///   effect was set (but for where it is), so that up is up and a
///   millimetre a millimetre whatever transforms the element is under.
///   Empty when they're the element's own.
/// - The box, `x0 y0 x1 y1` in the frame: the bounds the effect goes by,
///   the outline's own or those of everything distorted together with it.
/// - The outline: the path before the effect, as path data in the
///   element's own coordinates.
pub(super) const EFFECT: &str = "data-tl-effect";

struct Kept {
    /// With lengths in the frame's units.
    effect: Effect,
    frame: Affine,
    bounds: Bounds,
    outline: String,
}

pub(super) fn nums(text: &str) -> Option<Vec<f64>> {
    text.split_ascii_whitespace()
        .map(|v| v.parse::<f64>().ok().filter(|v| v.is_finite()))
        .collect()
}

/// A frame as it's kept: `a b c d`, or nothing for the element's own
/// coordinates.
pub(super) fn frame_text(f: Affine) -> String {
    if f == IDENTITY {
        return String::new();
    }
    format!("{} {} {} {}", f[0], f[1], f[2], f[3])
}

/// Whether path data `d` is still `path`. (To the decimals path data is
/// written with, and no closer: a sine worked out on another computer may
/// differ in its last place.)
pub(super) fn same_path(d: &str, path: &BezPath) -> bool {
    let (a, b) = (
        bezier::from_svg_d(d),
        bezier::from_svg_d(&bezier::to_svg_d(path)),
    );
    let near = |p: P, q: P| {
        let tol = 0.0015 + 1e-6 * p.x.abs().max(p.y.abs());
        (p.x - q.x).abs() <= tol && (p.y - q.y).abs() <= tol
    };
    !a.is_empty()
        && a.len() == b.len()
        && a.iter().zip(&b).all(|(x, y)| {
            x.closed == y.closed
                && x.anchors.len() == y.anchors.len()
                && x.anchors.iter().zip(&y.anchors).all(|(p, q)| {
                    near(p.p, q.p) && near(p.h_in, q.h_in) && near(p.h_out, q.h_out)
                })
        })
}

/// How many times longer a length of `frame` is in the design, for an
/// element whose coordinates `m` takes to the design.
pub(super) fn frame_scale(frame: Affine, m: Affine) -> f64 {
    let Some(back) = affine_inv(frame) else {
        return 1.0;
    };
    let g = crate::geom::affine_mul([m[0], m[1], m[2], m[3], 0.0, 0.0], back);
    // (To six decimals, all a transform is kept to: turned and turned
    // back, a millimetre is a millimetre.)
    ((g[0] * g[3] - g[1] * g[2]).abs().sqrt() * 1e6).round() / 1e6
}

impl Kept {
    fn text(&self) -> String {
        let frame = frame_text(self.frame);
        let b = self.bounds;
        format!(
            "{};{frame};{} {} {} {};{}",
            self.effect.text(),
            b.min.x,
            b.min.y,
            b.max.x,
            b.max.y,
            self.outline
        )
    }

    fn read(text: &str) -> Option<Kept> {
        let mut parts = text.splitn(4, ';');
        let (effect, frame, bounds, outline) =
            (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
        let frame = match nums(frame)?[..] {
            [] => IDENTITY,
            [a, b, c, d] => [a, b, c, d, 0.0, 0.0],
            _ => return None,
        };
        affine_inv(frame)?;
        let bounds = match nums(bounds)?[..] {
            [x0, y0, x1, y1] if x0 <= x1 && y0 <= y1 => Bounds {
                min: P::new(x0, y0),
                max: P::new(x1, y1),
            },
            _ => return None,
        };
        if outline.trim().is_empty() {
            return None;
        }
        Some(Kept {
            effect: Effect::read(effect)?,
            frame,
            bounds,
            outline: outline.to_string(),
        })
    }

    /// The outline, in the element's coordinates.
    fn base(&self) -> BezPath {
        bezier::from_svg_d(&self.outline)
    }

    /// The path the effect draws, in the element's coordinates.
    fn path(&self) -> Option<BezPath> {
        let back = affine_inv(self.frame)?;
        let framed = bezier::transform(&self.base(), self.frame);
        let drawn = self.effect.apply(&framed, self.bounds, MAX_ANCHORS);
        Some(bezier::transform(&drawn, back))
    }

    /// Whether path data `d` is still what the effect draws.
    fn draws(&self, d: &str) -> bool {
        self.path().is_some_and(|path| same_path(d, &path))
    }

    /// The box in the design, for an element whose coordinates `m` takes
    /// there: none once the element has been turned or stretched since
    /// (the box is then no box of the design's).
    fn design_bounds(&self, m: Affine) -> Option<Bounds> {
        let g =
            crate::geom::affine_mul([m[0], m[1], m[2], m[3], 0.0, 0.0], affine_inv(self.frame)?);
        let k = self.scale(m);
        let even = (g[0] - k).abs() <= 1e-5 * k
            && (g[3] - k).abs() <= 1e-5 * k
            && g[1].abs() <= 1e-5 * k
            && g[2].abs() <= 1e-5 * k;
        let at = P::new(m[4], m[5]);
        (even && k > 0.0).then(|| Bounds {
            min: self.bounds.min * k + at,
            max: self.bounds.max * k + at,
        })
    }

    /// [`frame_scale`], for an element whose coordinates `m` takes to the
    /// design.
    fn scale(&self, m: Affine) -> f64 {
        frame_scale(self.frame, m)
    }
}

/// The live effect kept with element `id`, if it has one that still draws
/// its path.
fn kept_in(by_id: &HashMap<&str, roxmltree::Node>, id: &str) -> Option<Kept> {
    let n = *by_id.get(id)?;
    if n.tag_name().name() != "path" {
        return None;
    }
    let kept = Kept::read(n.attribute(EFFECT)?)?;
    kept.draws(n.attribute("d")?).then_some(kept)
}

/// An object a Distort & Transform effect works on.
#[derive(Clone, Debug)]
pub struct EffectTarget {
    /// One of the element's shapes (its fill and its outline are one path).
    pub index: usize,
    /// Its outline before any effect (design units).
    pub base: BezPath,
    /// The effect it has, with lengths in design units.
    pub effect: Option<Effect>,
    /// The bounds that effect goes by (design units), for a path that
    /// hasn't been turned or stretched since it was set.
    pub bounds: Option<Bounds>,
}

/// Which bounds an effect goes by.
#[derive(Clone, Copy, Debug)]
pub enum Across {
    /// Each path's own.
    Each,
    /// Those of all the paths: they distort together, as one shape.
    Together,
    /// These (design units): a path's that was distorted together with
    /// others, changed now on its own.
    Within(Bounds),
}

impl PartialEq for Across {
    fn eq(&self, o: &Across) -> bool {
        match (self, o) {
            (Across::Each, Across::Each) | (Across::Together, Across::Together) => true,
            (Across::Within(a), Across::Within(b)) => a.min == b.min && a.max == b.max,
            _ => false,
        }
    }
}

/// The bounds each of `targets` is distorted by.
pub fn effect_bounds(targets: &[EffectTarget], across: Across) -> Vec<Bounds> {
    let own: Vec<Bounds> = targets.iter().map(|t| bezier::bounds(&t.base)).collect();
    match across {
        Across::Each => own,
        Across::Together => {
            let mut all = Bounds::empty();
            for b in own.iter().filter(|b| !b.is_empty()) {
                all.add(b.min);
                all.add(b.max);
            }
            vec![all; targets.len()]
        }
        Across::Within(b) => vec![b; targets.len()],
    }
}

impl Document {
    /// Whether any element keeps an effect (most documents have none: no
    /// need to read the XML to find out).
    pub fn has_effects(&self) -> bool {
        self.xml.contains(EFFECT)
    }

    /// What a Distort & Transform effect would work on among `indices`: the
    /// paths, one for each element, each with its outline as it is under the
    /// effect it has, if any. Not text (its outline is its letters').
    pub fn effect_targets(&self, indices: &[usize]) -> Vec<EffectTarget> {
        let Ok(tree) = self.parsed() else {
            return Vec::new();
        };
        let doc = self
            .has_effects()
            .then(|| crate::svg::parse_xml(&self.xml).ok())
            .flatten();
        let by_id = doc.as_ref().map(super::elements_by_id);
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for &index in indices {
            let Some(s) = self.shapes.get(index) else {
                continue;
            };
            if s.id.is_empty() || !seen.insert(s.id.as_str()) || self.lettering(index).is_some() {
                continue;
            }
            let Ok((path, m)) = self.usvg_path(&tree, index) else {
                continue;
            };
            out.push(match by_id.as_ref().and_then(|ids| kept_in(ids, &s.id)) {
                Some(kept) => EffectTarget {
                    index,
                    base: bezier::transform(&kept.base(), m),
                    effect: Some(kept.effect.scaled(kept.scale(m))),
                    bounds: kept.design_bounds(m),
                },
                None => EffectTarget {
                    index,
                    base: path,
                    effect: None,
                    bounds: None,
                },
            });
        }
        out
    }

    /// The effect shape `index`'s element has (lengths in design units).
    pub fn live_effect(&self, index: usize) -> Option<Effect> {
        if !self.has_effects() {
            return None;
        }
        self.effect_targets(&[index]).pop()?.effect
    }

    /// Put `effect` (lengths in design units) on the paths among `indices`,
    /// in place of any they have, each distorted by its own bounds or all
    /// by the bounds of the lot (`across`). The effect stays live: the
    /// element keeps it and its outline beside the path they draw. Basic
    /// shapes (a rectangle, a circle) become paths, as when they're edited
    /// point by point; text is left as it is. An effect that changes nothing
    /// takes off the one that's there. Returns how many paths it's on.
    pub fn set_effect(
        &mut self,
        indices: &[usize],
        effect: &Effect,
        across: Across,
    ) -> Result<usize> {
        if effect.is_identity() {
            return self.remove_effect(indices);
        }
        self.write_effects(indices, Some(effect), across)
    }

    /// Take the effects off the paths among `indices`: each is its outline
    /// again (with the rounded corners it had, still live). Returns how many
    /// had one.
    pub fn remove_effect(&mut self, indices: &[usize]) -> Result<usize> {
        if !self.has_effects() {
            return Ok(0);
        }
        self.write_effects(indices, None, Across::Each)
    }

    fn write_effects(
        &mut self,
        indices: &[usize],
        effect: Option<&Effect>,
        across: Across,
    ) -> Result<usize> {
        let uids: Vec<usize> = indices
            .iter()
            .filter_map(|&i| self.shapes.get(i))
            .map(|s| s.uid)
            .collect();
        self.sync()?;
        let resolve = |doc: &Document| -> Vec<usize> {
            uids.iter()
                .filter_map(|uid| doc.shapes.iter().position(|s| s.uid == *uid))
                .filter(|&i| doc.lettering(i).is_none())
                .collect()
        };
        // Basic shapes become paths first.
        if effect.is_some() {
            let idx = resolve(self);
            let doc = crate::svg::parse_xml(&self.xml).context("parsing document")?;
            let by_id = super::elements_by_id(&doc);
            let mut seen = HashSet::new();
            let mut basic: Vec<(usize, BezPath)> = Vec::new();
            for &i in &idx {
                let id = self.shapes[i].id.as_str();
                if id.is_empty() || !seen.insert(id) {
                    continue;
                }
                if by_id.get(id).is_some_and(|n| n.tag_name().name() != "path")
                    && let Ok(path) = self.edit_path(i)
                    && !path.is_empty()
                {
                    basic.push((i, path));
                }
            }
            drop(by_id);
            drop(doc);
            if !basic.is_empty() {
                self.set_paths(&basic)?;
            }
        }
        let idx = resolve(self);
        let targets = self.effect_targets(&idx);
        if targets.is_empty() {
            return Ok(0);
        }
        let boxes = effect_bounds(&targets, across);
        let tree = self.parsed()?;
        let doc = crate::svg::parse_xml(&self.xml).context("parsing document")?;
        let by_id = super::elements_by_id(&doc);
        let mut writes: Vec<(std::ops::Range<usize>, String)> = Vec::new();
        let mut written_ids: Vec<String> = Vec::new();
        let mut done = 0;
        for (k, (t, bounds)) in targets.iter().zip(boxes).enumerate() {
            let id = self.shapes[t.index].id.as_str();
            let Some(&n) = by_id.get(id) else {
                continue;
            };
            if n.tag_name().name() != "path" {
                continue;
            }
            let Some(d) = n.attributes().find(|a| a.name() == "d") else {
                continue;
            };
            let had = kept_in(&by_id, id);
            let attr = n.attributes().find(|a| a.name() == EFFECT);
            let (path_data, kept) = match effect {
                Some(e) => {
                    let (_, m) = self.usvg_path(&tree, t.index)?;
                    affine_inv(m).ok_or_else(|| anyhow!("the object is squashed flat"))?;
                    if bounds.is_empty() {
                        continue;
                    }
                    // The frame is the design, but for where it is.
                    let at = P::new(m[4], m[5]);
                    let kept = Kept {
                        effect: e.for_object(k),
                        frame: [m[0], m[1], m[2], m[3], 0.0, 0.0],
                        bounds: Bounds {
                            min: bounds.min - at,
                            max: bounds.max - at,
                        },
                        outline: match &had {
                            Some(h) => h.outline.clone(),
                            None => d.value().to_string(),
                        },
                    };
                    // (As it will be read back, to the last decimal.)
                    let text = kept.text();
                    let kept =
                        Kept::read(&text).ok_or_else(|| anyhow!("{id} can't take the effect"))?;
                    let path = kept.path().filter(|p| !p.is_empty());
                    let path = path.ok_or_else(|| anyhow!("the effect leaves nothing of {id}"))?;
                    let data = bezier::to_svg_d(&path);
                    if !data.chars().all(|c| c.is_ascii())
                        || data.contains("NaN")
                        || data.contains("inf")
                    {
                        bail!("the effect takes {id} too far");
                    }
                    (data, Some(text))
                }
                None => match &had {
                    Some(h) => (h.outline.clone(), None),
                    None => continue,
                },
            };
            // Satin guides' ends are kept by the segment they're on, which
            // is another one once an effect adds points.
            if let Some(a) = n.attributes().find(|a| a.name() == crate::stitch::satin_guides::ATTR)
                && let Some(g) = self.shapes.iter().filter(|s| s.id == id).find_map(|s| s.guides())
            {
                let (_, m) = self.usvg_path(&tree, t.index)?;
                let drawn = kept
                    .is_some()
                    .then(|| bezier::transform(&bezier::from_svg_d(&path_data), m));
                let text = g.through_effect(had.is_some(), &t.base, drawn).text();
                writes.push((a.range_value(), xml_escape(&text)));
            }
            if let Some(a) = attr {
                let r = a.range();
                let space = self.xml[..r.start].ends_with(|c: char| c.is_ascii_whitespace());
                writes.push((r.start - usize::from(space)..r.end, String::new()));
            }
            // (The new attribute goes in after the path data, which keeps
            // its closing quote.)
            let r = d.range_value();
            let quote = self.xml[r.end..].chars().next().unwrap_or('"');
            let keep = match kept {
                Some(text) => format!("{quote} {EFFECT}={quote}{}", xml_escape(&text)),
                None => String::new(),
            };
            writes.push((r, format!("{}{keep}", xml_escape(&path_data))));
            written_ids.push(id.to_string());
            done += 1;
        }
        drop(by_id);
        drop(doc);
        if writes.is_empty() {
            return Ok(0);
        }
        let uids: HashMap<_, _> = self
            .shapes
            .iter()
            .map(|s| ((s.id.clone(), s.part), s.uid))
            .collect();
        let before = self.xml.clone();
        self.xml = super::apply_edits(&self.xml, writes);
        self.import(&uids)?;
        if let Some(gone) = written_ids
            .iter()
            .find(|id| !self.shapes.iter().any(|s| s.id == **id))
        {
            self.xml = before;
            self.import(&uids)?;
            bail!("the effect leaves nothing of {gone}");
        }
        Ok(done)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::distort::{Kind, Transform};

    const SQUARE: &str = "M10 10L50 10L50 50L10 50Z";

    fn doc(body: &str) -> Document {
        let svg = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"100mm\" height=\"100mm\" viewBox=\"0 0 100 100\">{body}</svg>"
        );
        Document::from_svg(&svg, "t", None).unwrap()
    }

    fn square() -> Document {
        doc(&format!("<path id=\"a\" d=\"{SQUARE}\" fill=\"#c00\"/>"))
    }

    /// The shape from element `id` (which gains its stitch type's suffix
    /// once the document is written).
    fn at(d: &Document, id: &str) -> usize {
        let named = |s: &&crate::svg::Shape| s.id == id || s.id.starts_with(&format!("{id}_"));
        let s = d.shapes.iter().find(named).unwrap();
        d.shapes.iter().position(|o| o.uid == s.uid).unwrap()
    }

    fn attr(d: &Document, id: &str, name: &str) -> Option<String> {
        let id = d.shapes[at(d, id)].id.clone();
        let xml = crate::svg::parse_xml(&d.xml).unwrap();
        let n = xml
            .descendants()
            .find(|n| n.attribute("id") == Some(id.as_str()))?;
        n.attribute(name).map(str::to_string)
    }

    fn points(d: &Document, id: &str) -> usize {
        crate::distort::anchor_count(&d.edit_path(at(d, id)).unwrap())
    }

    fn size(d: &Document, id: &str) -> (f64, f64) {
        let b = bezier::bounds(&d.edit_path(at(d, id)).unwrap());
        (b.width(), b.height())
    }

    const ZIG: Effect = Effect::ZigZag {
        size: 10.0,
        relative: false,
        ridges: 3,
        smooth: false,
    };

    #[test]
    fn an_effect_stays_with_its_path_through_a_save() {
        let mut d = square();
        assert!(!d.has_effects());
        assert_eq!(d.live_effect(0), None);
        assert_eq!(d.set_effect(&[0], &ZIG, Across::Each).unwrap(), 1);
        assert_eq!(points(&d, "a"), 16);
        // 1 mm ridges either side of a 40 mm square.
        let (w, h) = size(&d, "a");
        assert!(
            (w - 420.0).abs() < 0.1 && (h - 420.0).abs() < 0.1,
            "{w} × {h}"
        );
        assert_eq!(d.live_effect(0), Some(ZIG));
        assert_ne!(attr(&d, "a", "d").as_deref(), Some(SQUARE));
        let again = Document::from_svg(&d.to_svg().unwrap(), "t", None).unwrap();
        assert_eq!(again.live_effect(at(&again, "a")), Some(ZIG));
        assert_eq!(points(&again, "a"), 16);
        // The outline under it is the square it was.
        let t = again.effect_targets(&[0]);
        assert_eq!(t.len(), 1);
        assert_eq!(crate::distort::anchor_count(&t[0].base), 4);
    }

    #[test]
    fn taking_the_effect_off_gives_the_path_back_as_it_was() {
        let mut d = square();
        d.set_effect(&[0], &Effect::Twist { angle: 60.0 }, Across::Each)
            .unwrap();
        assert_eq!(d.remove_effect(&[0]).unwrap(), 1);
        assert_eq!(attr(&d, "a", "d").as_deref(), Some(SQUARE));
        assert_eq!(attr(&d, "a", EFFECT), None);
        assert!(!d.has_effects());
        assert_eq!(d.remove_effect(&[0]).unwrap(), 0);
        // An effect that changes nothing takes it off too.
        d.set_effect(&[0], &Effect::Twist { angle: 60.0 }, Across::Each)
            .unwrap();
        assert_eq!(
            d.set_effect(&[0], &Effect::Twist { angle: 0.0 }, Across::Each)
                .unwrap(),
            1
        );
        assert_eq!(attr(&d, "a", "d").as_deref(), Some(SQUARE));
    }

    #[test]
    fn another_effect_replaces_the_one_that_is_there() {
        let mut d = square();
        d.set_effect(&[0], &ZIG, Across::Each).unwrap();
        let more = Effect::ZigZag {
            size: 10.0,
            relative: false,
            ridges: 5,
            smooth: false,
        };
        d.set_effect(&[0], &more, Across::Each).unwrap();
        // Ridges of the square, not ridges of the ridges.
        assert_eq!(points(&d, "a"), 24);
        assert_eq!(d.live_effect(0), Some(more));
        d.set_effect(&[0], &Effect::PuckerBloat { amount: 40.0 }, Across::Each)
            .unwrap();
        assert_eq!(points(&d, "a"), 4);
        assert_eq!(d.live_effect(0), Some(Effect::PuckerBloat { amount: 40.0 }));
        assert_eq!(d.xml.matches(EFFECT).count(), 1);
    }

    #[test]
    fn a_path_edited_by_hand_is_the_path_it_now_is() {
        let mut d = square();
        d.set_effect(&[0], &ZIG, Across::Each).unwrap();
        let mut path = d.edit_path(0).unwrap();
        path[0].anchors[0].p.x -= 30.0;
        d.set_path(0, &path).unwrap();
        assert_eq!(d.live_effect(0), None);
        assert!(!d.has_effects(), "the effect goes with the path it drew");
        assert_eq!(points(&d, "a"), 16);
        // And one changed behind its back, in the file.
        let mut d = square();
        d.set_effect(&[0], &ZIG, Across::Each).unwrap();
        let svg = d.to_svg().unwrap().replacen("d=\"M", "d=\"M0 0L5 5L", 1);
        let d = Document::from_svg(&svg, "t", None).unwrap();
        assert!(d.has_effects());
        assert_eq!(d.live_effect(at(&d, "a")), None);
        assert!(d.effect_targets(&[0])[0].effect.is_none());
    }

    #[test]
    fn a_moved_turned_or_scaled_path_keeps_its_effect() {
        let mut d = square();
        d.set_effect(&[0], &ZIG, Across::Each).unwrap();
        d.transform(&[0], [1.0, 0.0, 0.0, 1.0, 55.0, -20.0])
            .unwrap();
        assert_eq!(d.live_effect(0), Some(ZIG));
        let (s, c) = 30f64.to_radians().sin_cos();
        d.transform(&[0], [c, s, -s, c, 0.0, 0.0]).unwrap();
        assert_eq!(d.live_effect(0), Some(ZIG));
        // Twice the size: ridges twice as tall.
        d.transform(&[0], [2.0, 0.0, 0.0, 2.0, 0.0, 0.0]).unwrap();
        let Some(Effect::ZigZag { size, ridges, .. }) = d.live_effect(0) else {
            panic!("still a zig zag");
        };
        assert!((size - 20.0).abs() < 1e-3 && ridges == 3, "{size}");
        // Setting it again draws it for the path as it now lies.
        d.set_effect(&[0], &ZIG, Across::Each).unwrap();
        assert_eq!(d.live_effect(0), Some(ZIG));
        assert_eq!(points(&d, "a"), 16);
    }

    #[test]
    fn lengths_are_the_designs_whatever_the_element_is_under() {
        // A group that scales by 2.5 and turns a quarter.
        let mut d = doc(&format!(
            "<g transform=\"matrix(0 2.5 -2.5 0 80 10)\"><path id=\"a\" d=\"M0 0L10 0L10 10L0 10Z\" fill=\"#c00\"/></g>"
        ));
        let (w, _) = size(&d, "a");
        assert!((w - 250.0).abs() < 0.1, "{w}");
        d.set_effect(&[0], &ZIG, Across::Each).unwrap();
        let (w, h) = size(&d, "a");
        assert!(
            (w - 270.0).abs() < 0.2 && (h - 270.0).abs() < 0.2,
            "1 mm ridges: {w} × {h}"
        );
        assert_eq!(d.live_effect(0), Some(ZIG));
        // Free Distort's corners are the corners as they look, not as the element lies.
        let mut corners = crate::distort::UNIT_BOX;
        corners[1] = P::new(1.5, 0.0);
        d.set_effect(&[0], &Effect::FreeDistort { corners }, Across::Each)
            .unwrap();
        let (w, h) = size(&d, "a");
        assert!(
            (w - 375.0).abs() < 0.2 && (h - 250.0).abs() < 0.2,
            "{w} × {h}"
        );
    }

    #[test]
    fn a_basic_shape_becomes_a_path_to_take_an_effect() {
        let mut d = doc(
            "<rect id=\"r\" x=\"10\" y=\"10\" width=\"40\" height=\"20\" fill=\"#06c\"/><circle id=\"c\" cx=\"70\" cy=\"70\" r=\"10\" fill=\"#090\"/>",
        );
        let all: Vec<usize> = (0..d.shapes.len()).collect();
        assert_eq!(
            d.set_effect(&all, &Effect::PuckerBloat { amount: -60.0 }, Across::Each)
                .unwrap(),
            2
        );
        assert!(d.xml.contains("<path") && !d.xml.contains("<rect") && !d.xml.contains("<circle"));
        assert_eq!(d.shapes.len(), 2);
        for i in 0..2 {
            assert_eq!(
                d.live_effect(i),
                Some(Effect::PuckerBloat { amount: -60.0 })
            );
        }
        // Off again, each is the shape it was (as a path).
        d.remove_effect(&[0, 1]).unwrap();
        let (w, h) = size(&d, "r");
        assert!(
            (w - 400.0).abs() < 0.1 && (h - 200.0).abs() < 0.1,
            "{w} × {h}"
        );
    }

    #[test]
    fn several_distort_each_by_its_own_bounds_or_all_as_one() {
        let two = "<path id=\"a\" d=\"M0 0L20 0L20 20L0 20Z\" fill=\"#c00\"/><path id=\"b\" d=\"M60 0L80 0L80 20L60 20Z\" fill=\"#c00\"/>";
        let twist = Effect::Twist { angle: 90.0 };
        let mut each = doc(two);
        assert_eq!(each.set_effect(&[0, 1], &twist, Across::Each).unwrap(), 2);
        let mut one = doc(two);
        assert_eq!(
            one.set_effect(&[0, 1], &twist, Across::Together).unwrap(),
            2
        );
        // On its own a square twists about its own middle and stays where it
        // is; as one, the two swing round the middle of the pair.
        let (w, _) = size(&each, "a");
        assert!((w - 200.0).abs() < 30.0, "{w}");
        let a = bezier::bounds(&one.edit_path(at(&one, "a")).unwrap());
        let before = bezier::bounds(&doc(two).edit_path(0).unwrap());
        assert!(
            a.center().dist(before.center()) > 50.0,
            "{a:?} from {before:?}"
        );
        assert_eq!(one.live_effect(0), Some(twist));
        assert_eq!(one.live_effect(1), Some(twist));
        // Each knows the bounds it went by: one of the pair can be changed
        // on its own and stay where the pair's twist put it.
        let t = one.effect_targets(&[0]);
        let all = t[0].bounds.unwrap();
        assert!(
            (all.width() - 800.0).abs() < 0.01 && (all.height() - 200.0).abs() < 0.01,
            "{all:?}"
        );
        let was = one.edit_path(0).unwrap();
        one.set_effect(&[0], &twist, Across::Within(all)).unwrap();
        let now = one.edit_path(0).unwrap();
        assert!(
            was[0]
                .anchors
                .iter()
                .zip(&now[0].anchors)
                .all(|(a, b)| a.p.dist(b.p) < 0.05)
        );
        let own = each.effect_targets(&[0])[0].bounds.unwrap();
        assert!((own.width() - 200.0).abs() < 0.01, "{own:?}");
        // What's drawn at random differs from one object to the next.
        let mut d = doc(two);
        let rough = Effect::Roughen {
            size: 10.0,
            relative: false,
            detail: 4.0,
            smooth: false,
            seed: 3,
        };
        d.set_effect(&[0, 1], &rough, Across::Each).unwrap();
        let (a, b) = (d.edit_path(0).unwrap(), d.edit_path(1).unwrap());
        let shift = b[0].anchors[0].p - a[0].anchors[0].p;
        assert!(
            a[0].anchors
                .iter()
                .zip(&b[0].anchors)
                .any(|(p, q)| (q.p - p.p).dist(shift) > 1.0)
        );
    }

    #[test]
    fn a_copy_keeps_the_effect_and_copies_from_transform_are_one_object() {
        let mut d = square();
        d.set_effect(&[0], &ZIG, Across::Each).unwrap();
        let new = d.duplicate(&[0], P::new(100.0, 0.0)).unwrap();
        assert_eq!(d.live_effect(new[0]), Some(ZIG));
        assert_eq!(d.xml.matches(EFFECT).count(), 2);
        let mut d = square();
        let t = Transform {
            move_h: 450.0,
            copies: 1,
            ..Transform::default()
        };
        d.set_effect(&[0], &Effect::Transform(t), Across::Each)
            .unwrap();
        assert_eq!(d.shapes.len(), 1);
        let path = d.edit_path(0).unwrap();
        assert_eq!(path.len(), 2);
        assert!((bezier::bounds(&path).width() - 850.0).abs() < 0.1);
        assert_eq!(d.live_effect(0), Some(Effect::Transform(t)));
    }

    #[test]
    fn rounded_corners_under_an_effect_come_back_live_when_it_is_taken_off() {
        let mut d = square();
        let mut live = d.live_corners(0).unwrap();
        for k in 0..4 {
            live.set_radius((0, k), 50.0);
        }
        d.set_live_corners(0, &live).unwrap();
        assert!(!d.live_corners(0).unwrap().is_plain());
        let rounded = attr(&d, "a", "d").unwrap();
        d.set_effect(&[0], &Effect::PuckerBloat { amount: 30.0 }, Across::Each)
            .unwrap();
        // Under the effect the path is what the effect draws: no corners to drag.
        assert!(d.live_corners(0).unwrap().is_plain());
        assert_eq!(
            d.effect_targets(&[0])[0]
                .base
                .iter()
                .map(|sp| sp.anchors.len())
                .sum::<usize>(),
            8
        );
        d.remove_effect(&[0]).unwrap();
        assert_eq!(attr(&d, "a", "d"), Some(rounded));
        let back = d.live_corners(0).unwrap();
        assert!(!back.is_plain());
        assert!((back.radius((0, 0)) - 50.0).abs() < 0.01);
    }

    #[test]
    fn every_effect_is_live_on_a_curve_after_a_save() {
        for k in Kind::ALL {
            let e = match k.default_effect() {
                Effect::FreeDistort { mut corners } => {
                    corners[2] = P::new(1.3, 1.2);
                    Effect::FreeDistort { corners }
                }
                Effect::PuckerBloat { .. } => Effect::PuckerBloat { amount: 35.0 },
                Effect::Twist { .. } => Effect::Twist { angle: 75.0 },
                Effect::Transform(t) => Effect::Transform(Transform {
                    rotate: 20.0,
                    copies: 3,
                    scale_h: 80.0,
                    ..t
                }),
                e => e,
            };
            let mut d = doc(
                "<g transform=\"translate(7.25 3.5) rotate(17) scale(1.3)\"><ellipse id=\"e\" cx=\"30\" cy=\"30\" rx=\"20\" ry=\"12\" fill=\"#06c\" stroke=\"#000\"/></g>",
            );
            let all: Vec<usize> = (0..d.shapes.len()).collect();
            assert_eq!(d.set_effect(&all, &e, Across::Each).unwrap(), 1, "{k:?}");
            let again = Document::from_svg(&d.to_svg().unwrap(), "t", None).unwrap();
            let got = again
                .live_effect(at(&again, "e"))
                .unwrap_or_else(|| panic!("{k:?} is live"));
            assert_eq!(got.kind(), k);
            assert_eq!(Effect::read(&got.text()).map(|g| g.kind()), Some(k));
        }
    }

    #[test]
    fn single_quoted_path_and_collapsed_effect_do_not_corrupt_document() {
        let mut d = doc("<path id='a' d='M 0 0 C 10 20 30 20 40 0 C 30 -20 10 -20 0 0 Z' fill='#06c'/>");
        d.set_effect(&[0], &Effect::PuckerBloat { amount: 20.0 }, Across::Each)
            .unwrap();
        let saved = d.to_svg().unwrap();
        let reopened = Document::from_svg(&saved, "t", None).unwrap();
        assert!(reopened.live_effect(0).is_some());

        // A zero-scale Transform collapses the 2-anchor curve so usvg drops it:
        // set_effect must error and roll back, leaving the original shape intact.
        let before = d.shapes.len();
        let bad = Effect::Transform(Transform {
            scale_h: 0.0,
            scale_v: 0.0,
            ..Transform::default()
        });
        assert!(d.set_effect(&[0], &bad, Across::Each).is_err());
        assert_eq!(d.shapes.len(), before);
        assert!(d.live_effect(0).is_some());
    }
}

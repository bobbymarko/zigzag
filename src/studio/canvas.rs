//! Design canvas: view transform, stitch rendering, selection and hit testing.

use eframe::egui::{self, Color32, Pos2, Rect, Stroke, Vec2};
use zigzag::design::Design;
use zigzag::geom::P;
use zigzag::svg::Shape;
pub use zigzag::editor::tools::canvas::{StitchView};
pub use zigzag::editor::stitches::{
    DrawOptions, color32, contrasting, dashed_within, mix, needle_points, shaded,
};

pub use zigzag::editor::view::View;

pub use zigzag_studio_ui::paint_overlay;

/// The few colors of the window's look the tools draw in.
pub fn look(ctx: &egui::Context) -> zigzag::editor::overlay::Look {
    let p = crate::theme::pal(ctx);
    zigzag::editor::overlay::Look {
        desk: p.desk,
        accent: p.accent,
        error: p.error,
        secondary: p.secondary,
        toolbar: p.toolbar,
        pixels_per_point: ctx.pixels_per_point(),
    }
}

/// How much detail fits in a length in points: what it's multiplied by
/// before it's judged. It's the interface size, so that a design is drawn
/// the same at every interface size, where a point is more or fewer pixels.
pub fn detail(ctx: &egui::Context) -> f32 {
    ctx.zoom_factor()
}









/// One stitch as shaded thread: shadow, body and a highlight, with the ends
/// pulled in a little where the needle goes through.
fn thread_segment(out: &mut Vec<egui::Shape>, a: Pos2, b: Pos2, w: f32, shade: &[Color32; 3]) {
    let d = b - a;
    let len = d.length();
    if len < 0.5 {
        return;
    }
    let u = d / len;
    let inset = (w * 0.3).min(len * 0.2);
    let (a, b) = (a + u * inset, b - u * inset);
    out.push(egui::Shape::line_segment([a, b], Stroke::new(w, shade[0])));
    out.push(egui::Shape::line_segment(
        [a, b],
        Stroke::new(w * 0.72, shade[1]),
    ));
    // The highlight along the middle, not toward the light: rows of a fill
    // overlap, and which of two covers the other's edge comes of the order
    // they were sewn in (unlike edges would show where a fill sewn in
    // halves meets).
    let (ha, hb) = (a.lerp(b, 0.15), a.lerp(b, 0.85));
    out.push(egui::Shape::line_segment(
        [ha, hb],
        Stroke::new((w * 0.22).max(0.8), shade[2]),
    ));
}

/// A tessellated stitch plan, kept between frames (see [`draw_design_cached`]).
#[derive(Default)]
pub struct StitchMesh {
    /// One mesh per color block, keyed by that block's stitches and how
    /// they're drawn: a change to one object re-tessellates only its
    /// block(s), not the whole design.
    blocks: Vec<MeshEntry>,
    /// Each block's stitches hashed ([`block_key`]), for the plan
    /// `generation` they were hashed from: a scan of every stitch once per
    /// plan, not every frame.
    keys: Option<(u64, Vec<u64>)>,
    /// With a stitch limit (the player, a sew in progress): the block being
    /// sewn, as far as it's drawn. It grows by the new stitches only.
    partial: Option<Partial>,
}

struct Partial {
    entry: MeshEntry,
    /// The block's stitches in the mesh.
    upto: usize,
}

pub(crate) struct MeshEntry {
    key: u64,
    /// Where the design's origin was on screen when the mesh was last
    /// placed: panning shifts the mesh in place.
    origin: Pos2,
    mesh: std::sync::Arc<egui::Mesh>,
}

impl MeshEntry {
    /// `mesh`, made with the design's origin at `origin`.
    pub(crate) fn new(key: u64, origin: Pos2, mesh: egui::Mesh) -> Self {
        MeshEntry { key, origin, mesh: std::sync::Arc::new(mesh) }
    }

    /// What the mesh is drawn with: a picture's texture, or none of its own.
    #[cfg(test)]
    pub(crate) fn texture(&self) -> egui::TextureId {
        self.mesh.texture_id
    }

    /// Put the mesh where the design's origin is now (`origin`), moving it
    /// in place if the view was panned (the painter dropped its copy of
    /// the last frame's mesh, so nothing is cloned).
    fn place(&mut self, origin: Pos2) {
        let shift = origin - self.origin;
        if shift.length() >= 1e-3 {
            std::sync::Arc::make_mut(&mut self.mesh).translate(shift);
            self.origin = origin;
        }
    }

    /// Draw the mesh with the design's origin at `origin`.
    pub(crate) fn paint(&mut self, painter: &egui::Painter, origin: Pos2) {
        self.place(origin);
        painter.add(egui::Shape::Mesh(self.mesh.clone()));
    }

    /// Draw the mesh through a design-space transform `m` (a gesture in
    /// progress): a copy with every vertex moved, which is far cheaper
    /// than tessellating the block's stitches again.
    pub(crate) fn paint_through(
        &mut self,
        painter: &egui::Painter,
        origin: Pos2,
        rect: Rect,
        view: &View,
        m: zigzag::geom::Affine,
    ) {
        self.place(origin);
        // Screen q = C + (p - c)·s for design p. With p' = A·p + t:
        // q' = A·(q - C) + C + s·(A·c + t - c).
        let c = view.center;
        let s = view.scale as f64 / 10.0;
        let cx = rect.center().x as f64;
        let cy = rect.center().y as f64;
        let kx = cx + s * (m[0] * c.x + m[2] * c.y + m[4] - c.x);
        let ky = cy + s * (m[1] * c.x + m[3] * c.y + m[5] - c.y);
        let (a, b, cc, d) = (m[0] as f32, m[1] as f32, m[2] as f32, m[3] as f32);
        let (kx, ky, cx, cy) = (kx as f32, ky as f32, cx as f32, cy as f32);
        let mut mesh = (*self.mesh).clone();
        for v in &mut mesh.vertices {
            let (dx, dy) = (v.pos.x - cx, v.pos.y - cy);
            v.pos = Pos2::new(a * dx + cc * dy + kx, b * dx + d * dy + ky);
        }
        painter.add(egui::Shape::Mesh(std::sync::Arc::new(mesh)));
    }
}

pub(crate) fn tessellate(ctx: &egui::Context, ppp: f32, shapes: Vec<egui::Shape>) -> egui::Mesh {
    // (No prepared discs: the needle points' small circles tessellate as paths.)
    let (font_size, discs) = (ctx.fonts(|f| f.font_image_size()), Vec::new());
    let options = ctx.tessellation_options(|o| *o);
    let mut t = egui::epaint::Tessellator::new(ppp, options, font_size, discs);
    let mut mesh = egui::Mesh::default();
    for s in shapes {
        t.tessellate_shape(s, &mut mesh);
    }
    mesh
}

/// A block's stitches, hashed (so a mesh can be reused while they're the same).
fn block_key(blk: &zigzag::design::Block) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    blk.color.hash(&mut h);
    blk.runs.len().hash(&mut h);
    for r in &blk.runs {
        r.pts.len().hash(&mut h);
        r.trim_before.hash(&mut h);
        // Every point: cheap next to tessellating them.
        for p in &r.pts {
            p.x.to_bits().hash(&mut h);
            p.y.to_bits().hash(&mut h);
        }
    }
    h.finish()
}

/// Draw the stitch plan; returns where the last stitch drawn is. Each color block's
/// thousands of thread segments are tessellated once into a mesh, reused
/// frame after frame (hovering, selecting, editing points, typing) until
/// that block, the zoom or how stitches are shown changes; panning moves
/// the meshes. Blocks being moved, scaled or rotated keep their mesh too,
/// drawn through the gesture's transform (`opt.moving`). With a stitch
/// limit (the player, a sew in progress), finished blocks are drawn from
/// their meshes and the one in progress grows by its new stitches.
///
/// `generation` changes whenever `d` does (a new plan): the per-block
/// hashes are computed once per generation rather than every frame.
pub fn draw_design_cached(
    painter: &egui::Painter,
    rect: Rect,
    view: &View,
    d: &Design,
    opt: &DrawOptions,
    generation: u64,
    cache: &mut Option<StitchMesh>,
) -> Option<Pos2> {
    use std::hash::{Hash, Hasher};
    let limited = opt.limit != usize::MAX;
    let mut remaining = opt.limit;
    let ctx = painter.ctx();
    let ppp = ctx.pixels_per_point();
    let style_key = {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (view.scale.to_bits(), ppp.to_bits(), opt.thread_mm.to_bits()).hash(&mut h);
        (opt.background, opt.view == StitchView::Lines, opt.faded).hash(&mut h);
        h.finish()
    };
    let origin = view.to_screen(rect, P::default());
    let cache = cache.get_or_insert_with(StitchMesh::default);
    // The blocks' hashes, from the last frame when the plan hasn't changed.
    let fresh = match &cache.keys {
        Some((g, keys)) => *g == generation && keys.len() == d.blocks.len(),
        None => false,
    };
    if !fresh {
        cache.keys = Some((generation, d.blocks.iter().map(block_key).collect()));
    }
    let block_keys = cache.keys.take().map(|(_, k)| k).unwrap_or_default();
    let moving: Option<&[bool]> = opt.moving.as_ref().map(|(on, _)| on.as_slice());
    // Entries from the last frame, matched to this frame's blocks by key
    // (in order; a block that changed gets a fresh mesh). Taken out as
    // they're matched, so a pan can move each mesh in place.
    let mut old: Vec<Option<MeshEntry>> = std::mem::take(&mut cache.blocks)
        .into_iter()
        .map(Some)
        .collect();
    let mut last: Option<Pos2> = None;
    let jump_stroke = Stroke::new(1.0, opt.shown(Color32::from_gray(140)));
    let one = |k: usize| -> Vec<bool> {
        let mut v = vec![false; d.blocks.len()];
        v[k] = true;
        v
    };
    for (k, blk) in d.blocks.iter().enumerate() {
        let count: usize = blk.runs.iter().map(|r| r.pts.len()).sum();
        if opt.hides_block(d, k) {
            remaining = remaining.saturating_sub(count);
            last = None;
            continue;
        }
        if limited && remaining == 0 {
            break;
        }
        let through = match (&opt.moving, moving) {
            (Some((_, m)), Some(on)) if on.get(k).copied().unwrap_or(false) => Some(*m),
            _ => None,
        };
        let at = |p: P| match through {
            Some(m) => view.to_screen(rect, zigzag::geom::affine_apply(m, p)),
            None => view.to_screen(rect, p),
        };
        // The jump into this block, drawn directly (it depends on the
        // block before, so it's not part of either mesh).
        let first = blk.runs.first().and_then(|r| r.pts.first()).map(|&p| at(p));
        if let (Some(a), Some(b)) = (last, first)
            && opt.show_jumps
            && a.distance(b) > 1.0
        {
            let mut dashes = Vec::new();
            dashed_within(&mut dashes, &[a, b], painter.clip_rect(), jump_stroke, 4.0, 3.0);
            painter.extend(dashes);
        }
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (
            style_key,
            opt.show_jumps,
            block_keys.get(k).copied().unwrap_or(0),
        )
            .hash(&mut h);
        let key = h.finish();
        if limited && count > remaining {
            // The block being sewn: drawn as far as the limit.
            if through.is_some() {
                let one = one(k);
                let mut shapes = Vec::new();
                if opt.copy {
                    design_shapes(
                        detail(ctx),
                        rect,
                        view,
                        d,
                        &DrawOptions {
                            limit: remaining,
                            moving: None,
                            ..opt.clone()
                        },
                        Some(rect),
                        Some((&one, true)),
                        false,
                        &mut shapes,
                    );
                }
                let end = design_shapes(
                    detail(ctx),
                    rect,
                    view,
                    d,
                    &DrawOptions {
                        limit: remaining,
                        ..opt.clone()
                    },
                    Some(rect),
                    Some((&one, true)),
                    false,
                    &mut shapes,
                );
                painter.extend(shapes);
                last = end.or(last);
            } else {
                let p = partial_block(
                    ctx,
                    ppp,
                    rect,
                    view,
                    blk,
                    opt,
                    key,
                    origin,
                    remaining,
                    cache.partial.take(),
                );
                last = stitch_at(blk, remaining - 1)
                    .map(|p| view.to_screen(rect, p))
                    .or(last);
                cache.partial = Some(p);
                let p = cache.partial.as_mut().unwrap();
                p.entry.paint(painter, origin);
            }
            break;
        }
        remaining = remaining.saturating_sub(count);
        let entry = match old
            .iter()
            .position(|e| e.as_ref().is_some_and(|e| e.key == key))
        {
            Some(i) => old[i].take().unwrap(),
            None => {
                let mut shapes = Vec::new();
                let flags = one(k);
                design_shapes(
                    detail(ctx),
                    rect,
                    view,
                    d,
                    &DrawOptions {
                        moving: None,
                        ..opt.clone()
                    },
                    None,
                    Some((&flags, true)),
                    false,
                    &mut shapes,
                );
                MeshEntry {
                    key,
                    origin,
                    mesh: std::sync::Arc::new(tessellate(ctx, ppp, shapes)),
                }
            }
        };
        cache.blocks.push(entry);
        let entry = cache.blocks.last_mut().unwrap();
        match through {
            Some(m) => {
                if opt.copy {
                    entry.paint(painter, origin);
                }
                entry.paint_through(painter, origin, rect, view, m)
            }
            None => entry.paint(painter, origin),
        }
        last = blk
            .runs
            .last()
            .and_then(|r| r.pts.last())
            .map(|&p| at(p))
            .or(last);
    }
    cache.keys = Some((generation, block_keys));
    last
}

/// Stitch `i` of a block (counting through its runs).
fn stitch_at(blk: &zigzag::design::Block, mut i: usize) -> Option<P> {
    for r in &blk.runs {
        if i < r.pts.len() {
            return Some(r.pts[i]);
        }
        i -= r.pts.len();
    }
    None
}

/// The mesh of a block's first `upto` stitches, grown from `prev` (the
/// last frame's) when it's the same block drawn the same way, so only the
/// stitches sewn since are tessellated.
#[allow(clippy::too_many_arguments)]
fn partial_block(
    ctx: &egui::Context,
    ppp: f32,
    rect: Rect,
    view: &View,
    blk: &zigzag::design::Block,
    opt: &DrawOptions,
    key: u64,
    origin: Pos2,
    upto: usize,
    prev: Option<Partial>,
) -> Partial {
    let (mut entry, from) = match prev {
        Some(mut p) if p.entry.key == key && p.upto <= upto => {
            p.entry.place(origin);
            (p.entry, p.upto)
        }
        _ => (
            MeshEntry {
                key,
                origin,
                mesh: std::sync::Arc::new(egui::Mesh::default()),
            },
            0,
        ),
    };
    if from < upto {
        // Stitches from..upto, with the one before so the line joins up
        // (on its own when it ends the run before: a jump, not a stitch).
        let start = from.saturating_sub(1);
        let mut runs = Vec::new();
        let mut s = 0;
        for r in &blk.runs {
            let e = s + r.pts.len();
            let (lo, hi) = (s.max(start), e.min(upto));
            if lo < hi {
                runs.push(zigzag::design::Run {
                    pts: r.pts[lo - s..hi - s].to_vec(),
                    trim_before: r.trim_before,
                });
            }
            s = e;
        }
        let piece = Design {
            blocks: vec![zigzag::design::Block {
                color: blk.color,
                runs,
            }],
            ..Design::default()
        };
        let mut shapes = Vec::new();
        design_shapes(
            detail(ctx),
            rect,
            view,
            &piece,
            &DrawOptions {
                limit: usize::MAX,
                moving: None,
                hidden: None,
                ..opt.clone()
            },
            None,
            None,
            from > 0,
            &mut shapes,
        );
        let more = tessellate(ctx, ppp, shapes);
        std::sync::Arc::make_mut(&mut entry.mesh).append(more);
    }
    Partial { entry, upto }
}

/// The shapes that draw the stitch plan (only those inside `clip`, when
/// given). Returns the position of the last stitch drawn.
/// `blocks`: draw only the blocks whose flag is (or isn't) set.
#[allow(clippy::too_many_arguments)]
fn design_shapes(
    detail: f32,
    rect: Rect,
    view: &View,
    d: &Design,
    opt: &DrawOptions,
    clip: Option<Rect>,
    blocks: Option<(&[bool], bool)>,
    skip_first_needle: bool,
    out: &mut Vec<egui::Shape>,
) -> Option<Pos2> {
    let w = (opt.thread_mm * view.scale).max(1.0);
    let mut remaining = opt.limit;
    let mut skip_first = skip_first_needle;
    let mut last: Option<Pos2> = None;
    let jump_stroke = Stroke::new(1.0, opt.shown(Color32::from_gray(140)));
    let clip = clip.map(|c| c.expand(w * 2.0));
    let seen = |p: Pos2| clip.is_none_or(|c| c.contains(p));
    for (k, blk) in d.blocks.iter().enumerate() {
        if let Some((on, want)) = blocks
            && on.get(k).copied().unwrap_or(false) != want
        {
            // (A jump line isn't drawn to or from a block left out.)
            last = None;
            continue;
        }
        if opt.hides_block(d, k) {
            let count: usize = blk.runs.iter().map(|r| r.pts.len()).sum();
            remaining = remaining.saturating_sub(count);
            last = None;
            continue;
        }
        let moved = opt
            .moving
            .as_ref()
            .and_then(|(on, m)| on.get(k).copied().unwrap_or(false).then_some(*m));
        let shade = [
            mix(blk.color, [0, 0, 0], 0.5),
            color32(blk.color),
            mix(blk.color, [255, 255, 255], 0.45),
        ]
        .map(|c| opt.shown(c));
        let base = shade[1];
        let line = opt.shown(contrasting(blk.color, opt.background));
        for run in &blk.runs {
            if remaining == 0 {
                return last;
            }
            let n = run.pts.len().min(remaining);
            remaining -= n;
            let pts: Vec<Pos2> = match moved {
                Some(m) => run.pts[..n]
                    .iter()
                    .map(|&p| view.to_screen(rect, zigzag::geom::affine_apply(m, p)))
                    .collect(),
                None => run.pts[..n]
                    .iter()
                    .map(|&p| view.to_screen(rect, p))
                    .collect(),
            };
            if let (Some(a), Some(&b)) = (last, pts.first())
                && opt.show_jumps
                && a.distance(b) > 1.0
            {
                match clip {
                    Some(c) => dashed_within(out, &[a, b], c, jump_stroke, 4.0, 3.0),
                    None => out.extend(egui::Shape::dashed_line(&[a, b], jump_stroke, 4.0, 3.0)),
                }
            }
            match opt.view {
                StitchView::Lines => {
                    if pts.len() >= 2 {
                        out.push(egui::Shape::line(pts.clone(), Stroke::new(1.0, line)));
                    }
                    // Needle points once there's room to see them.
                    if needle_points(detail, view) {
                        let r = (view.scale * 0.06).clamp(1.2, 2.2);
                        let start = usize::from(skip_first && !pts.is_empty());
                        skip_first = false;
                        for &q in pts[start..].iter().filter(|q| seen(**q)) {
                            out.push(egui::Shape::circle_filled(q, r, line));
                        }
                    }
                }
                // (Shapes aren't drawn here: see `of_stitches`.)
                StitchView::Thread | StitchView::Shapes if shaded(detail, w) => {
                    for s in pts.windows(2) {
                        if seen(s[0]) || seen(s[1]) {
                            thread_segment(out, s[0], s[1], w, &shade);
                        }
                    }
                }
                StitchView::Thread | StitchView::Shapes => {
                    if pts.len() >= 2 {
                        out.push(egui::Shape::line(pts.clone(), Stroke::new(w, base)));
                    }
                }
            }
            last = pts.last().copied().or(last);
        }
    }
    last
}




/// A shape's outline, dashed (see `zigzag::editor::canvas::draw_outline`).
pub fn draw_outline(painter: &egui::Painter, rect: Rect, view: &View, shape: &Shape, stroke: Stroke) {
    let mut o = zigzag::editor::overlay::Overlay::default();
    zigzag::editor::canvas::draw_outline(&mut o, rect, painter.clip_rect(), view, shape, stroke);
    paint_overlay(painter, o);
}

#[allow(unused_imports)]
pub use zigzag::editor::hit::{dist_to_polyline, hit_test, hit_test_where, is_two_rails, outline_hit_where};

/// The hoop: a sheet of fabric as big as its sewing field, lifted off the
/// desk with a soft shadow, a faint center mark and a small size label.
/// `area` (View › Sewing Area) also draws where the machine can sew, in the
/// hoop's own shape, and `area` mm inside it, where the presser foot stays
/// clear of the frame. A design outside it (`over`) turns the edge red: the
/// sheet's, or in a hoop of another shape that shape's, shown for it.
#[allow(clippy::too_many_arguments)]
pub fn draw_hoop(
    painter: &egui::Painter,
    rect: Rect,
    view: &View,
    hoop: zigzag::hoop::Hoop,
    label: &str,
    over: bool,
    area: Option<f64>,
    cloth: crate::cloth_view::Ground,
) {
    let p = crate::theme::pal(painter.ctx());
    let (w_mm, h_mm) = hoop.size();
    let shaped = hoop.shape != zigzag::hoop::HoopShape::Rect;
    let a = view.to_screen(rect, P::new(-w_mm * 5.0, -h_mm * 5.0));
    let b = view.to_screen(rect, P::new(w_mm * 5.0, h_mm * 5.0));
    let r = Rect::from_two_pos(a, b);
    let radius = (8.0 * view.scale / 8.0).clamp(4.0, 24.0);
    let shadow = egui::Shadow {
        offset: [0, 4],
        blur: 18,
        spread: 0,
        color: Color32::from_black_alpha(if p.dark { 120 } else { 40 }),
    };
    painter.add(shadow.as_shape(r, radius));
    crate::cloth_view::fill(painter, r, radius, rect, view, cloth);
    let edge = if over && !shaped {
        p.error
    } else {
        Color32::from_black_alpha(if p.dark { 90 } else { 45 })
    };
    painter.rect_stroke(
        r,
        radius,
        Stroke::new(if over && !shaped { 2.0 } else { 1.0 }, edge),
        egui::StrokeKind::Outside,
    );
    // Center mark, like the hoop's template sheet.
    let c = view.to_screen(rect, P::default());
    let luma = 0.2126 * cloth.color[0] as f32
        + 0.7152 * cloth.color[1] as f32
        + 0.0722 * cloth.color[2] as f32;
    let mark = if luma < 120.0 {
        Color32::from_white_alpha(65)
    } else {
        Color32::from_black_alpha(40)
    };
    let line = |h: zigzag::hoop::Hoop| -> Vec<Pos2> {
        let mut pts: Vec<Pos2> =
            h.outline(24).into_iter().map(|(x, y)| view.to_screen(rect, P::new(x * 10.0, y * 10.0))).collect();
        pts.extend(pts.first().copied());
        pts
    };
    let ink = |alpha: u8| if luma < 120.0 { Color32::from_white_alpha(alpha) } else { Color32::from_black_alpha(alpha) };
    if area.is_some() || (over && shaped) {
        let stroke = if over { Stroke::new(2.0, p.error) } else { Stroke::new(1.5, ink(150)) };
        painter.add(egui::Shape::line(line(hoop), stroke));
    }
    if let Some(safe) = area.filter(|&mm| mm > 0.0).and_then(|mm| hoop.inset(mm)) {
        painter.extend(egui::Shape::dashed_line(&line(safe), Stroke::new(1.0, ink(100)), 5.0, 4.0));
    }
    let s = Stroke::new(1.0, mark);
    painter.line_segment([c - Vec2::new(8.0, 0.0), c + Vec2::new(8.0, 0.0)], s);
    painter.line_segment([c - Vec2::new(0.0, 8.0), c + Vec2::new(0.0, 8.0)], s);
    painter.text(
        r.left_top() + Vec2::new(2.0, -6.0),
        egui::Align2::LEFT_BOTTOM,
        label,
        egui::FontId::proportional(11.0),
        if over { p.error } else { p.secondary },
    );
}

#[cfg(test)]
mod perf_bench {
    use crate::app::Studio;
    use eframe::egui::Vec2;
    use egui_kittest::Harness;

    fn time(h: &mut Harness<'static, Studio>, what: &str) {
        h.run_steps(3);
        let t = std::time::Instant::now();
        for _ in 0..20 {
            h.step();
        }
        let shapes = h.output().shapes.clone();
        let n = shapes.len();
        let tt = std::time::Instant::now();
        let _ = h.ctx.tessellate(shapes, 1.0);
        println!(
            "{what}: frame {:.2} ms, tessellate {:.2} ms ({n} shapes)",
            t.elapsed().as_secs_f64() * 1000.0 / 20.0,
            tt.elapsed().as_secs_f64() * 1000.0
        );
    }

    #[test]
    #[ignore]
    fn idle_frame_cost() {
        let png = std::path::PathBuf::from(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/examples/agent-badge-preview.png"
        ));
        let mut h = Harness::builder()
            .with_size(Vec2::new(1600.0, 1000.0))
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(None, None),
            );
        let doc = zigzag::document::Document::open(&png).unwrap();
        h.state_mut().set_document(doc);
        h.run_steps(5);
        println!("stitches {}", h.state().ed.design.stitch_count());
        time(&mut h, "idle, nothing selected");
        let big = (0..h.state().ed.doc.shapes.len())
            .max_by_key(|&i| {
                h.state()
                    .ed.doc
                    .edit_path(i)
                    .map(|p| p[0].anchors.len())
                    .unwrap_or(0)
            })
            .unwrap();
        h.state_mut().set_selection(&[big]);
        time(&mut h, "idle, big shape selected");
        h.state_mut().ed.doc.shapes[big].params.kind = Some(zigzag::params::Kind::Satin);
        h.state_mut().ed.dirty = true;
        h.run_steps(30);
        time(&mut h, "idle, big satin selected");
        h.state_mut().ed.doc.shapes[big].params.kind = None;
        h.state_mut().ed.dirty = true;
        h.run_steps(30);
        h.state_mut().set_tool(crate::app::Tool::Direct);
        time(&mut h, "direct tool on big shape");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zigzag::design::{Block, Run};

    /// Dashes are only made for the part of a line that's in view, and are
    /// where the whole line's dashes are.
    #[test]
    fn a_dashed_line_is_only_made_where_it_shows() {
        let rect = Rect::from_min_size(Pos2::new(0.0, 0.0), Vec2::new(100.0, 100.0));
        let stroke = Stroke::new(1.0, Color32::WHITE);
        let ends = |shapes: &[egui::Shape]| -> Vec<(f32, f32)> {
            shapes
                .iter()
                .map(|s| match s {
                    egui::Shape::LineSegment { points, .. } => (points[0].x, points[1].x),
                    _ => panic!("a dash is a line"),
                })
                .collect()
        };
        // A line 100,000 points long through the view: a few dozen dashes,
        // not thirty thousand.
        let line = [Pos2::new(-50_000.0, 50.0), Pos2::new(50_000.0, 50.0)];
        let mut cut = Vec::new();
        dashed_within(&mut cut, &line, rect, stroke, 4.0, 3.0);
        assert!((10..40).contains(&cut.len()), "{}", cut.len());
        let whole = ends(&egui::Shape::dashed_line(&line, stroke, 4.0, 3.0));
        for (a, b) in ends(&cut) {
            if a > 0.0 && b < 100.0 {
                assert!(
                    whole.iter().any(|&(x, y)| (x - a).abs() < 0.05 && (y - b).abs() < 0.05),
                    "a dash at {a}–{b} that the whole line hasn't"
                );
            }
        }
        // One that misses the view: none.
        let mut none = Vec::new();
        dashed_within(&mut none, &[Pos2::new(-500.0, 300.0), Pos2::new(900.0, 300.0)], rect, stroke, 4.0, 3.0);
        assert!(none.is_empty());
        // One wholly inside: as before.
        let short = [Pos2::new(10.0, 10.0), Pos2::new(60.0, 40.0)];
        let mut same = Vec::new();
        dashed_within(&mut same, &short, rect, stroke, 4.0, 3.0);
        assert_eq!(same.len(), egui::Shape::dashed_line(&short, stroke, 4.0, 3.0).len());
    }

    fn zigzag_design() -> Design {
        let run = |y: f64, n: usize, trim: bool| Run {
            pts: (0..n)
                .map(|i| P::new(i as f64 * 20.0, y + if i % 2 == 0 { 0.0 } else { 30.0 }))
                .collect(),
            trim_before: trim,
        };
        Design {
            blocks: vec![
                Block {
                    color: [200, 30, 30],
                    runs: vec![run(0.0, 40, true), run(100.0, 25, true)],
                },
                Block {
                    color: [30, 30, 200],
                    runs: vec![run(200.0, 50, true)],
                },
            ],
            ..Design::default()
        }
    }

    /// Vertices drawn, and where the needle is, with the stitches up to `limit`.
    fn draw(
        ctx: &egui::Context,
        d: &Design,
        limit: usize,
        cache: &mut Option<StitchMesh>,
    ) -> (usize, Option<Pos2>) {
        let mut needle = None;
        let mut out = ctx.run_pass(egui::RawInput::default(), |ctx| {
            let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0));
            let painter = egui::Painter::new(ctx.clone(), egui::LayerId::background(), rect);
            let opt = DrawOptions {
                show_jumps: false,
                limit,
                thread_mm: 0.4,
                view: StitchView::Thread,
                background: [255, 255, 255],
                moving: None,
                copy: false,
                hidden: None,
                faded: false,
            };
            let view = View {
                center: P::new(400.0, 100.0),
                scale: 10.0,
            };
            needle = draw_design_cached(&painter, rect, &view, d, &opt, 1, cache);
        });
        let vertices = out
            .shapes
            .iter()
            .map(|c| match &c.shape {
                egui::Shape::Mesh(m) => m.vertices.len(),
                _ => 0,
            })
            .sum();
        // This headless test inspects geometry without uploading textures.
        out.textures_delta.clear();
        (vertices, needle)
    }

    #[test]
    fn a_stitch_limit_grows_the_mesh_to_the_same_picture() {
        let ctx = egui::Context::default();
        let d = zigzag_design();
        let mut stepped = None;
        for limit in [1, 7, 39, 40, 41, 52, 65, 66, 90] {
            let grown = draw(&ctx, &d, limit, &mut stepped);
            let whole = draw(&ctx, &d, limit, &mut None);
            assert_eq!(grown, whole, "at {limit}");
        }
        // Back to an earlier stitch: drawn again from the start of its block.
        assert_eq!(
            draw(&ctx, &d, 20, &mut stepped),
            draw(&ctx, &d, 20, &mut None)
        );
        // No limit: everything.
        let all = draw(&ctx, &d, usize::MAX, &mut None);
        assert_eq!(draw(&ctx, &d, 115, &mut stepped).0, all.0);
        // The last stitch, (980, 230), with the view centered on (400, 100).
        assert_eq!(all.1, Some(egui::pos2(980.0, 430.0)));
    }

    #[test]
    fn a_copy_being_dragged_is_drawn_where_it_was_as_well() {
        // The second block carried 30 mm to the right: moved, its
        // stitches are drawn once, there; as a copy, there and where they
        // were (the same again).
        let d = zigzag_design();
        let drawn = |moving: Option<(Vec<bool>, zigzag::geom::Affine)>, copy: bool| {
            let ctx = egui::Context::default();
            let mut xs: Vec<f32> = Vec::new();
            let mut out = ctx.run_pass(egui::RawInput::default(), |ctx| {
                let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0));
                let painter = egui::Painter::new(ctx.clone(), egui::LayerId::background(), rect);
                let opt = DrawOptions {
                    show_jumps: false,
                    limit: usize::MAX,
                    thread_mm: 0.4,
                    view: StitchView::Thread,
                    background: [255, 255, 255],
                    moving: moving.clone(),
                    copy,
                    hidden: None,
                    faded: false,
                };
                let view = View {
                    center: P::new(400.0, 100.0),
                    scale: 10.0,
                };
                draw_design_cached(&painter, rect, &view, &d, &opt, 1, &mut None);
            });
            let mut vertices = 0;
            for c in &out.shapes {
                if let egui::Shape::Mesh(m) = &c.shape {
                    vertices += m.vertices.len();
                    xs.extend(m.vertices.iter().map(|v| v.pos.x));
                }
            }
            out.textures_delta.clear();
            let far = xs.iter().copied().fold(f32::MIN, f32::max);
            (vertices, far)
        };
        let carry = Some((vec![false, true], [1.0, 0.0, 0.0, 1.0, 300.0, 0.0]));
        let (still, far) = drawn(None, false);
        let (moved, far_moved) = drawn(carry.clone(), false);
        let (copied, far_copied) = drawn(carry, true);
        assert_eq!(moved, still, "moved: the same stitches, elsewhere");
        assert!(
            (far_moved - far - 300.0).abs() < 1.0,
            "{far_moved} from {far}"
        );
        // The second block's stitches, twice.
        let second = {
            let one = Design {
                blocks: vec![d.blocks[1].clone()],
                ..Design::default()
            };
            let ctx = egui::Context::default();
            draw(&ctx, &one, usize::MAX, &mut None).0
        };
        assert_eq!(copied, still + second, "the copy, and what it's a copy of");
        assert!((far_copied - far_moved).abs() < 1.0);
    }
}

#[cfg(test)]
mod stays_on_the_canvas {
    use crate::app::{Studio, Tool};
    use eframe::egui::{self, Rect, Vec2};
    use egui_kittest::Harness;

    /// What's drawn over the canvas and on past its left or right edge, over
    /// a dock, and isn't cut off there. (Not what lies under the whole
    /// canvas: the window's background.)
    fn over_the_docks(h: &Harness<'_, Studio>) -> Vec<Rect> {
        let c = h.state().ws.canvas_rect;
        h.output()
            .shapes
            .iter()
            .filter(|s| {
                let r = s.shape.visual_bounding_rect();
                let clip = s.clip_rect;
                r.is_finite()
                    && r.intersects(c.shrink(1.0))
                    && !r.contains_rect(c)
                    && ((r.left() < c.left() - 1.0 && clip.left() < c.left() - 0.5)
                        || (r.right() > c.right() + 1.0 && clip.right() > c.right() + 0.5))
            })
            .map(|s| s.shape.visual_bounding_rect())
            .collect()
    }

    #[test]
    fn nothing_on_the_canvas_is_drawn_over_the_docks() {
        // An iPad-sized window with both docks open: a narrow canvas, the
        // tools' option bars wider than it.
        let badge = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/badge.svg");
        let mut s = Studio::with_file(Some(badge), Some(2));
        s.dock.toggle(crate::dock::PanelId::Agent);
        let mut h = Harness::builder()
            .with_size(Vec2::new(1000.0, 760.0))
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), s);
        h.run_steps(3);
        let c = h.state().ws.canvas_rect;
        assert!(c.width() < 320.0, "a narrow canvas: {c:?}");
        // The selection's task bar.
        let over = over_the_docks(&h);
        assert!(over.is_empty(), "with a selection: {over:?}");
        for tool in [
            Tool::Brush,
            Tool::Pencil,
            Tool::Blob,
            Tool::Smooth,
            Tool::Shape,
            Tool::Pen,
            Tool::Text,
            Tool::Rotate,
            Tool::Gradient,
        ] {
            h.state_mut().set_tool(tool);
            h.run_steps(3);
            let over = over_the_docks(&h);
            assert!(over.is_empty(), "{tool:?}: {over:?}");
        }
    }

    /// The bars floating over the canvas, and any part of one that's past
    /// its edges (cut off).
    fn bars_cut_off(h: &Harness<'_, Studio>) -> Vec<Rect> {
        let c = h.state().ws.canvas_rect;
        h.ctx.memory(|m| {
            m.areas()
                .visible_layer_ids()
                .into_iter()
                .filter(|l| matches!(l.order, egui::Order::Middle | egui::Order::Foreground))
                .filter_map(|l| m.area_rect(l.id))
                .filter(|r| r.intersects(c) && !c.expand(0.5).contains_rect(*r))
                .collect()
        })
    }

    #[test]
    fn the_bars_on_a_narrow_canvas_wrap_to_fit_it() {
        let badge = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/badge.svg");
        let mut s = Studio::with_file(Some(badge), Some(2));
        s.dock.toggle(crate::dock::PanelId::Agent);
        let mut h = Harness::builder()
            .with_size(Vec2::new(1000.0, 760.0))
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), s);
        h.run_steps(4);
        let cut = bars_cut_off(&h);
        assert!(
            cut.is_empty(),
            "the task bar: {cut:?} on {:?}",
            h.state().ws.canvas_rect
        );
        for tool in [
            Tool::Brush,
            Tool::Pencil,
            Tool::Blob,
            Tool::Smooth,
            Tool::Shape,
            Tool::Pen,
        ] {
            h.state_mut().set_tool(tool);
            h.run_steps(4);
            let cut = bars_cut_off(&h);
            assert!(
                cut.is_empty(),
                "{tool:?}: {cut:?} on {:?}",
                h.state().ws.canvas_rect
            );
        }
    }

    #[test]
    fn dashed_within_keeps_dashes_across_short_polyline_chords() {
        use super::dashed_within;
        use eframe::egui::{self, Color32, Pos2, Rect, Stroke};
        let pts: Vec<Pos2> = (0..=20).map(|k| Pos2::new(k as f32 * 2.0, 10.0)).collect();
        let mut shapes = Vec::new();
        dashed_within(
            &mut shapes,
            &pts,
            Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(100.0, 20.0)),
            Stroke::new(1.0, Color32::RED),
            6.0,
            4.0,
        );
        // 40 px with 6 px dash / 4 px gap should cover 24 px of drawn ink
        // across the 2 px chords, not drop mid-dash chords.
        let drawn: f32 = shapes
            .iter()
            .map(|s| match s {
                egui::Shape::LineSegment { points, .. } => points[0].distance(points[1]),
                _ => 0.0,
            })
            .sum();
        assert!((drawn - 24.0).abs() < 1e-3, "drawn={drawn}");
        // Non-finite points are ignored cleanly.
        let mut bad = Vec::new();
        dashed_within(
            &mut bad,
            &[Pos2::new(f32::NAN, 0.0), Pos2::new(10.0, 0.0)],
            Rect::from_min_max(Pos2::ZERO, Pos2::new(100.0, 20.0)),
            Stroke::new(1.0, Color32::RED),
            6.0,
            4.0,
        );
        assert!(bad.is_empty());
    }
}

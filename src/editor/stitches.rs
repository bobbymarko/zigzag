//! The stitches as the GPU draws them, whichever API draws them (the
//! studio's OpenGL and wgpu renderers, a native app's wgpu): each color
//! block's thread segments go into a vertex buffer once, in design units,
//! and stay there until the block changes (a new plan); every frame is
//! then a handful of uniforms per block ([`FrameDraw`], planned by
//! [`StitchFrames::plan`]). The thread's material, the culling, the
//! stitch player's limit and the gesture's transform are worked out here;
//! a renderer only makes buffers ([`Store::sync`]) and draws.
//!
//! Also the stitch looks every drawing shares: when thread is shaded,
//! when needle points show, a thread's color against the fabric, and the
//! dashed jumps.

use super::overlay::Overlay;
use super::tools::canvas::StitchView;
use super::view::View;
use crate::design::Design;
use crate::geom::{Bounds, P};
use epaint::emath::{Pos2, Rect};
use epaint::{Color32, Shape, Stroke};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

/// Whether thread `w` points wide is drawn shaded, as a round thread (any
/// thinner and it's a flat line: there's nowhere to put the shading).
pub fn shaded(detail: f32, w: f32) -> bool {
    w * detail >= 2.2
}

/// Whether the Lines view shows needle points at `view`: once there's room
/// to see them.
pub fn needle_points(detail: f32, view: &View) -> bool {
    view.scale * detail > 10.0
}

pub fn color32(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

#[derive(Clone, Debug)]
pub struct DrawOptions {
    pub show_jumps: bool,
    /// Draw only the first N stitches (stitch player).
    pub limit: usize,
    /// Rendered thread thickness, mm.
    pub thread_mm: f32,
    pub view: StitchView,
    /// The fabric color behind the stitches.
    pub background: [u8; 3],
    /// Blocks being moved, scaled or rotated (one flag per block) and the
    /// transform so far: their stitches are drawn through it, so the
    /// gesture shows live without re-planning anything until it ends.
    pub moving: Option<(Vec<bool>, crate::geom::Affine)>,
    /// What's moving is a copy being dragged off (Option held): those
    /// blocks are drawn where they were as well, as they'll stay.
    pub copy: bool,
    /// An object whose stitches aren't drawn (text being typed with every
    /// letter deleted: its frame and caret show instead).
    pub hidden: Option<usize>,
    /// Stitches still to sew: each drawn faded toward the fabric's color.
    /// (The stitches, not a wash laid over them: that would hide the
    /// fabric, the grid and the pictures around them as well.)
    pub faded: bool,
}

/// How far stitches still to sew are faded toward the fabric's color.
const FADE: f32 = 190.0 / 255.0;

impl DrawOptions {
    /// Block `k` of `d` is only the hidden object's.
    pub fn hides_block(&self, d: &Design, k: usize) -> bool {
        match self.hidden {
            Some(i) => d.block_shapes.get(k).is_some_and(|v| v.as_slice() == [i]),
            None => false,
        }
    }

    /// An opaque color of the stitches (or their jumps) as it's drawn:
    /// `c`, or faded.
    pub fn shown(&self, c: Color32) -> Color32 {
        if self.faded { mix([c.r(), c.g(), c.b()], self.background, FADE) } else { c }
    }

    /// What the shaders fade each stitch's shaded color toward, and how far.
    fn fade(&self) -> [f32; 4] {
        let [r, g, b, _] = color32(self.background).to_normalized_gamma_f32();
        [r, g, b, if self.faded { FADE } else { 0.0 }]
    }
}

fn luminance(c: [u8; 3]) -> f32 {
    let lin = |v: u8| {
        let v = v as f32 / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2])
}

/// `a` moved toward `b` by `t`.
pub fn mix(a: [u8; 3], b: [u8; 3], t: f32) -> Color32 {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(m(a[0], b[0]), m(a[1], b[1]), m(a[2], b[2]))
}

/// The thread color, pushed toward black or white when it would disappear
/// into the fabric behind it.
pub fn contrasting(thread: [u8; 3], background: [u8; 3]) -> Color32 {
    let (lt, lb) = (luminance(thread), luminance(background));
    let ratio = (lt.max(lb) + 0.05) / (lt.min(lb) + 0.05);
    if ratio >= 2.2 {
        return color32(thread);
    }
    let toward = if lb > 0.4 { [0, 0, 0] } else { [255, 255, 255] };
    mix(thread, toward, 0.55)
}

/// A dashed line along `pts`, only the part of it inside `rect`.
///
/// `Shape::dashed_line` makes a shape for every dash of the whole
/// line, on screen or not: zoomed in, one long jump is hundreds of them and
/// a selected traced outline thousands, every frame. Here each piece is cut
/// to `rect` first, its dashes where they'd be on the whole line (so they
/// stay put as the view moves).
pub fn dashed_within(
    out: &mut Vec<Shape>,
    pts: &[Pos2],
    rect: Rect,
    stroke: Stroke,
    dash: f32,
    gap: f32,
) {
    let period = dash + gap;
    if !(period > 0.0 && period.is_finite() && dash > 0.0 && dash.is_finite()) {
        return;
    }
    // (Wider than what shows by a whole dash and gap: a dash cut short at
    // the cut is out of sight.)
    let r = rect.expand(period + stroke.width);
    let mut along = 0.0f32;
    for w in pts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let len = a.distance(b);
        if !len.is_finite() || len <= 0.0 {
            continue;
        }
        if let Some((t0, t1)) = clip_segment(a, b, r) {
            let (p, q) = (a + (b - a) * t0, a + (b - a) * t1);
            let seg = p.distance(q);
            if seg.is_finite() && seg > 0.0 {
                let dir = (q - p) / seg;
                let at = (along + t0 * len) % period;
                if at < dash {
                    let end = (dash - at).min(seg);
                    out.push(Shape::line_segment([p, p + dir * end], stroke));
                }
                let mut pos = period - at;
                while pos < seg {
                    let end = (pos + dash).min(seg);
                    out.push(Shape::line_segment(
                        [p + dir * pos, p + dir * end],
                        stroke,
                    ));
                    pos += period;
                }
            }
        }
        along += len;
    }
}

/// The part of the segment `a`–`b` inside `r`, as the two places along it
/// (0 at `a`, 1 at `b`); none if it misses `r`.
fn clip_segment(a: Pos2, b: Pos2, r: Rect) -> Option<(f32, f32)> {
    if !(a.x.is_finite() && a.y.is_finite() && b.x.is_finite() && b.y.is_finite()) {
        return None;
    }
    let (mut t0, mut t1) = (0.0f32, 1.0f32);
    let d = b - a;
    for (p, q) in [
        (-d.x, a.x - r.min.x),
        (d.x, r.max.x - a.x),
        (-d.y, a.y - r.min.y),
        (d.y, r.max.y - a.y),
    ] {
        if p == 0.0 {
            if q < 0.0 {
                return None;
            }
        } else {
            let t = q / p;
            if p < 0.0 {
                t0 = t0.max(t);
            } else {
                t1 = t1.min(t);
            }
            if t0 > t1 {
                return None;
            }
        }
    }
    Some((t0, t1))
}

// One periodic, colorless yarn material shared by both GPU backends.
// The alpha silhouette and the ply relief are baked once, not per pixel.
// Each level is a box-filtered copy of the previous one.
/// The thread material's texture size (its first mip level).
pub const MATERIAL_SIZE: [u32; 2] = [256, 64];
/// Its mip levels, down to 1×1.
pub const MATERIAL_LEVELS: u32 = MATERIAL_SIZE[0].ilog2() + 1;

// Two channels suffice: relief and coverage. Keep the same mip chain
// on GL and WebGPU, without storing three copies of the luminance.
/// The thread material (relief, coverage per texel), every mip level
/// after the first: general yarn, or `satin`'s fuller strand.
pub fn thread_material(satin: bool) -> Vec<u8> {
    let [mut w, mut h] = MATERIAL_SIZE;
    let mut data = Vec::with_capacity((w * h * 8 / 3 + 8) as usize);
    for y in 0..h {
        for x in 0..w {
            let phase = (x as f32 + 0.5) / w as f32 * std::f32::consts::TAU;
            let v = (y as f32 + 0.5) / h as f32 * 2.0 - 1.0;
            let center = 0.040 * phase.sin();
            let width = if satin {
                // A fuller strand with less pronounced grooves.
                0.965 + 0.025 * (phase * 2.0).cos()
            } else {
                0.925 + 0.070 * (phase * 2.0).cos()
                    + 0.012 * (phase * 3.0 + 0.6).sin()
            };
            let alpha = ((width - (v - center).abs()) * h as f32 * 0.5 + 0.5).clamp(0.0, 1.0);
            let across = ((v - center) / width).clamp(-1.0, 1.0);
            let twist = (phase * 2.0 + across * 2.6).cos();
            let groove = (0.5 + 0.5 * twist).powi(2);
            let relief = if satin {
                // Keep the ply texture; darken the sides of the rounded strand.
                0.96 - 0.14 * groove + 0.045 * (phase + across * 1.7).cos()
                    - 0.10 * across * across
            } else {
                0.98 - 0.26 * groove
                    + 0.025 * (phase * 8.0 + across * 9.0).cos()
            };
            data.extend([
                (255.0 * relief.clamp(0.0, 1.0)).round() as u8,
                (alpha * 255.0).round() as u8,
            ]);
        }
    }
    let mut start = 0;
    while w > 1 || h > 1 {
        let nw = (w / 2).max(1);
        let nh = (h / 2).max(1);
        for y in 0..nh {
            for x in 0..nw {
                for c in 0..2 {
                    let mut sum = 0u32;
                    for dy in 0..2 {
                        for dx in 0..2 {
                            let i = ((2 * y + dy).min(h - 1) * w + (2 * x + dx).min(w - 1)) * 2 + c;
                            sum += data[start + i as usize] as u32;
                        }
                    }
                    data.push(((sum + 2) / 4) as u8);
                }
            }
        }
        start += (w * h * 2) as usize;
        w = nw;
        h = nh;
    }
    data
}

/// Frames a block's buffers may go unused before they're freed.
const KEEP_FRAMES: u64 = 240;

struct BlockInfo {
    key: u64,
    bounds: Bounds,
    materials: Option<Arc<[MaterialSpan]>>,
}

impl BlockInfo {
    // Conservative bounds of the *whole* block, through the same affine
    // as the shader. Include the thread and the antialiasing fringe.
    fn visible(&self, view: &View, rect: Rect, clip: Rect, m: crate::geom::Affine, pad: f32) -> bool {
        if self.bounds.is_empty() {
            return false;
        }
        let mut screen = Rect::NOTHING;
        for x in [self.bounds.min.x, self.bounds.max.x] {
            for y in [self.bounds.min.y, self.bounds.max.y] {
                screen.extend_with(view.to_screen(rect, crate::geom::affine_apply(m, P::new(x, y))));
            }
        }
        screen.expand(pad).intersects(clip)
    }
}


/// The blocks on the GPU, `B` being a renderer's buffers for one.
pub struct Store<B> {
    pub blocks: HashMap<u64, Resident<B>>,
    /// Uploaded on the render thread at the next paint: (key, the frame
    /// it was last wanted, its segments and points).
    pending: Vec<(u64, u64, Vec<f32>, Vec<f32>)>,
    /// Upload every block again at the next paint (the upload bench).
    pub flush: bool,
}

pub struct Resident<B> {
    pub bufs: B,
    pub n_segs: u32,
    pub n_pts: u32,
    used: u64,
}

impl<B> Store<B> {
    pub fn new() -> Self {
        Store {
            blocks: HashMap::new(),
            pending: Vec::new(),
            flush: false,
        }
    }

    /// A frame planned: drop what no frame wants any more, keep or have
    /// uploaded the blocks it draws, and keep the design's others.
    pub fn take(&mut self, plan: &StitchPlan, d: &Design) {
        self.drop_unwanted(plan.frame);
        for &(key, k) in &plan.wanted {
            if let Some(blk) = d.blocks.get(k) {
                self.want(key, blk, plan.frame);
            }
        }
        for &key in &plan.kept {
            self.keep(key, plan.frame);
        }
    }

    /// This frame draws block `key`: keep it, or have it uploaded.
    fn want(&mut self, key: u64, blk: &crate::design::Block, frame: u64) {
        if let Some(b) = self.blocks.get_mut(&key)
            && !self.flush
        {
            b.used = frame;
        } else if let Some(p) = self.pending.iter_mut().find(|p| p.0 == key) {
            p.1 = frame;
        } else {
            let (segs, pts) = block_data(blk);
            self.pending.push((key, frame, segs, pts));
        }
    }

    /// Before a frame's wants: uploads waiting while no paint ran (a canvas
    /// hidden, say) that no frame since wanted are dropped, so a design
    /// changing meanwhile doesn't pile up its every version.
    fn drop_unwanted(&mut self, frame: u64) {
        self.pending.retain(|p| p.1 + 2 >= frame);
    }

    /// Block `key` is the design's but not drawn this frame (the player
    /// hasn't reached it, or it's hidden): kept if it's here, not uploaded.
    fn keep(&mut self, key: u64, frame: u64) {
        if let Some(b) = self.blocks.get_mut(&key) {
            b.used = frame;
        }
    }

    /// On the render thread: make the pending blocks' buffers (`make`),
    /// and hand blocks unused for a while to `free`.
    pub fn sync(
        &mut self,
        frame: u64,
        mut make: impl FnMut(&[f32], &[f32]) -> Option<B>,
        mut free: impl FnMut(B),
    ) {
        let pending = std::mem::take(&mut self.pending);
        if std::mem::take(&mut self.flush) {
            for (_, b) in self.blocks.drain() {
                free(b.bufs);
            }
        }
        if !pending.is_empty() {
            let at = std::time::Instant::now();
            let mut bytes = 0;
            for (key, _, segs, pts) in pending {
                let Some(bufs) = make(&segs, &pts) else {
                    continue;
                };
                bytes += 4 * (segs.len() + pts.len());
                if let Some(old) = self.blocks.insert(
                    key,
                    Resident {
                        bufs,
                        n_segs: (segs.len() / 4) as u32,
                        n_pts: (pts.len() / 2) as u32,
                        used: frame,
                    },
                ) {
                    free(old.bufs);
                }
            }
            bench::uploaded(bytes, at.elapsed());
        }
        let stale: Vec<u64> = self
            .blocks
            .iter()
            .filter(|(_, b)| b.used + KEEP_FRAMES < frame)
            .map(|(k, _)| *k)
            .collect();
        for k in stale {
            if let Some(b) = self.blocks.remove(&k) {
                free(b.bufs);
            }
        }
    }

    /// Bytes of stitch data on the GPU.
    pub fn bytes(&self) -> usize {
        self.blocks
            .values()
            .map(|b| 16 * b.n_segs as usize + 8 * b.n_pts as usize)
            .sum()
    }
}

/// One block's draw for a frame.
pub struct Cmd {
    pub key: u64,
    pub materials: Option<Arc<[MaterialSpan]>>,
    /// Segments (and points) to draw: fewer than the block has when the
    /// player is part way through it.
    pub segs: u32,
    pub pts: u32,
    pub color: [f32; 4],
    /// Design → canvas points: linear part (column major) and origin.
    pub lin: [f32; 4],
    pub origin: [f32; 2],
}

/// A contiguous range of instances in the existing segment buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MaterialSpan {
    pub end: u32,
    pub satin: bool,
}

impl Cmd {
    /// Preserve sewing order and clip to the player's current segment count.
    pub fn material_ranges(&self, count: u32) -> impl Iterator<Item = (Range<u32>, bool)> + '_ {
        let spans = self.materials.as_deref().unwrap_or(&[]);
        let mut start = 0;
        spans.iter().copied().chain(std::iter::once(MaterialSpan { end: count, satin: false }))
            .filter_map(move |span| {
                let end = span.end.min(count);
                let range = start..end;
                start = end;
                (!range.is_empty()).then_some((range, span.satin))
            })
    }
}

/// Use the owner of each segment's ending point. Metadata is optional
/// (e.g. imported machine files); unknown stitches use the general yarn.
fn material_spans(block: &crate::design::Block, owners: &[Vec<(usize, usize)>], satin: &HashSet<usize>) -> Option<Arc<[MaterialSpan]>> {
    if satin.is_empty() { return None; }
    let mut spans: Vec<MaterialSpan> = Vec::new();
    let mut offset = 0;
    for (i, run) in block.runs.iter().enumerate() {
        let count = run.pts.len().saturating_sub(1) as u32;
        let mut start = 0;
        let mut is_satin = false;
        let mut push = |end: u32, satin: bool| {
            if let Some(last) = spans.last_mut().filter(|last| last.satin == satin) {
                last.end = end;
            } else {
                spans.push(MaterialSpan { end, satin });
            }
        };
        if let Some(owners) = owners.get(i) {
            for &(point, shape) in owners {
                let end = (point.saturating_sub(1) as u32).min(count);
                if end > start {
                    push(offset + end, is_satin);
                    start = end;
                }
                is_satin = satin.contains(&shape);
            }
        }
        if start < count {
            push(offset + count, is_satin);
        }
        offset += count;
    }
    // No special material: one draw, no allocation in the hot path.
    spans.iter().any(|span| span.satin).then(|| spans.into())
}

/// What a frame draws: one [`Cmd`] per block on screen, and how.
pub struct FrameDraw {
    pub cmds: Vec<Cmd>,
    /// The canvas's size, points.
    pub size: [f32; 2],
    pub ppp: f32,
    /// Half the thread width, points.
    pub half: f32,
    /// Round-thread shading (else a flat line).
    pub shade: bool,
    pub realistic: bool,
    /// Strength of the resolved fiber and silhouette detail.
    pub fiber_detail: f32,
    /// Needle points' radius (points), in the Lines view when zoomed in.
    pub point_r: Option<f32>,
    /// The color the stitches are faded toward, once shaded, and how far
    /// (0: not at all).
    pub fade: [f32; 4],
}

/// Fiber relief fades in only once a strand is resolved. Broad lighting
/// stays visible at smaller sizes, independently of the fiber detail.
fn thread_detail(w: f32, ppp: f32) -> f32 {
    let t = ((w * ppp.max(0.5) - 4.0) / 5.0).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl FrameDraw {
    // The Realistic shader uses the same uniform slot for its broad
    // lighting strength. Compute it once per draw, not per fragment.
    pub fn lighting_or_aa(&self, aa: f32) -> f32 {
        if self.realistic {
            let (px, _) = self.px_aa();
            let t = ((self.half / px - 0.5 - 0.35) / 0.95).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        } else {
            aa
        }
    }

    pub fn detail_or_shade(&self) -> f32 {
        if self.realistic {
            self.fiber_detail
        } else if self.shade {
            1.0
        } else {
            0.0
        }
    }

    /// Antialiasing: one device pixel (in points), and that as a fraction
    /// of the half width.
    pub fn px_aa(&self) -> (f32, f32) {
        let px = 1.0 / self.ppp.max(0.5);
        (px, (px / self.half).clamp(0.05, 1.0))
    }
}

/// Hash and bounds of the stitches, computed together once per generation.

fn block_info(blk: &crate::design::Block) -> BlockInfo {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    // (Not its colour: that's given with each draw, so a thread changed
    // or another chart chosen draws the same buffers.)
    let mut bounds = Bounds::empty();
    blk.runs.len().hash(&mut h);
    for r in &blk.runs {
        r.pts.len().hash(&mut h);
        for p in &r.pts {
            p.x.to_bits().hash(&mut h);
            p.y.to_bits().hash(&mut h);
            bounds.add(*p);
        }
    }
    BlockInfo { key: h.finish(), bounds, materials: None }
}

/// A block's segments (a, b per segment, in sewing order) and its points.
fn block_data(blk: &crate::design::Block) -> (Vec<f32>, Vec<f32>) {
    let n: usize = blk.runs.iter().map(|r| r.pts.len()).sum();
    let mut segs = Vec::with_capacity(n * 4);
    let mut pts = Vec::with_capacity(n * 2);
    for r in &blk.runs {
        for s in r.pts.windows(2) {
            segs.extend_from_slice(&[s[0].x as f32, s[0].y as f32, s[1].x as f32, s[1].y as f32]);
        }
        for p in &r.pts {
            pts.extend_from_slice(&[p.x as f32, p.y as f32]);
        }
    }
    (segs, pts)
}

/// The floats as bytes, for an upload.
pub fn bytes(v: &[f32]) -> &[u8] {
    // SAFETY: f32 has no padding or invalid bit patterns; the slice is
    // read, never written, for the upload.
    unsafe { std::slice::from_raw_parts(v.as_ptr() as *const u8, std::mem::size_of_val(v)) }
}

/// Measurements for comparing the renderers (`ZIGZAG_BENCH`, see
/// `crate::render_bench`): what was uploaded, and when stitches were
/// first drawn. Nearly free when no one reads them.
pub mod bench {
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{Duration, Instant};

    static START: OnceLock<Instant> = OnceLock::new();
    static FIRST: OnceLock<Duration> = OnceLock::new();
    static BYTES: AtomicU64 = AtomicU64::new(0);
    static UPLOAD_NS: AtomicU64 = AtomicU64::new(0);
    static PAINT_NS: AtomicU64 = AtomicU64::new(0);
    static GPU_NS: AtomicU64 = AtomicU64::new(0);
    static GPU_N: AtomicU64 = AtomicU64::new(0);

    /// Whether to time the stitches on the GPU (`ZIGZAG_GPU_TIME=1`): a
    /// copy of each frame's draws into a texture, timed.
    pub fn timing() -> bool {
        static ON: OnceLock<bool> = OnceLock::new();
        *ON.get_or_init(|| std::env::var_os("ZIGZAG_GPU_TIME").is_some())
    }

    /// A timed copy of a frame's stitches took `took` on the GPU.
    pub fn gpu_time(took: Duration) {
        GPU_NS.fetch_add(took.as_nanos() as u64, Ordering::Relaxed);
        GPU_N.fetch_add(1, Ordering::Relaxed);
    }

    /// The GPU times since the last call: their total and how many.
    pub fn take_gpu() -> (Duration, u64) {
        (
            Duration::from_nanos(GPU_NS.swap(0, Ordering::Relaxed)),
            GPU_N.swap(0, Ordering::Relaxed),
        )
    }

    /// The process started (first thing in `main`).
    pub fn start() {
        let _ = START.set(Instant::now());
    }

    /// How many times each frame's stitches are drawn
    /// (`ZIGZAG_GPU_REPEAT`, for the bench: makes the GPU's share of a
    /// frame the stitches').
    pub fn repeat() -> usize {
        static R: OnceLock<usize> = OnceLock::new();
        *R.get_or_init(|| {
            std::env::var("ZIGZAG_GPU_REPEAT")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(1usize)
                .max(1)
        })
    }

    pub fn uploaded(bytes: usize, took: Duration) {
        BYTES.fetch_add(bytes as u64, Ordering::Relaxed);
        UPLOAD_NS.fetch_add(took.as_nanos() as u64, Ordering::Relaxed);
    }

    /// A paint callback drew `n` segments, its CPU side taking `took`.
    pub fn painted(n: u32, took: Duration) {
        PAINT_NS.fetch_add(took.as_nanos() as u64, Ordering::Relaxed);
        if n > 0
            && let Some(s) = START.get()
            && FIRST.set(s.elapsed()).is_ok()
            && std::env::var_os("ZIGZAG_BENCH").is_some()
        {
            eprintln!(
                "bench: first stitches drawn {:.0} ms after start",
                s.elapsed().as_secs_f64() * 1e3
            );
        }
    }

    /// Bytes uploaded, time spent uploading, and time in the paint
    /// callbacks (CPU side, uploads included), since the last call.
    pub fn take() -> (u64, Duration, Duration) {
        (
            BYTES.swap(0, Ordering::Relaxed),
            Duration::from_nanos(UPLOAD_NS.swap(0, Ordering::Relaxed)),
            Duration::from_nanos(PAINT_NS.swap(0, Ordering::Relaxed)),
        )
    }

    pub fn since_start() -> Duration {
        START.get().map(|s| s.elapsed()).unwrap_or_default()
    }

    pub fn first_stitches() -> Option<Duration> {
        FIRST.get().copied()
    }
}

/// Each design's blocks as the GPU knows them (content hash, bounds,
/// materials), worked out once per plan generation.
#[derive(Default)]
pub struct StitchFrames {
    /// Per slot (the design, the design as sent to the machine).
    keys: Vec<Option<(u64, Vec<BlockInfo>)>>,
}

/// What the window says about the frame the stitches are drawn in.
pub struct StitchLook {
    /// The window's frame number (however many times it draws stitches:
    /// the sewing view and review panes draw more than once).
    pub frame: u64,
    pub pixels_per_point: f32,
    /// The window's zoom (see [`shaded`]).
    pub detail: f32,
    /// What can show (the painter's clip).
    pub clip: Rect,
    /// The Realistic look asked for and drawable here.
    pub realistic: bool,
}

/// A frame of stitches, planned.
pub struct StitchPlan {
    pub draw: FrameDraw,
    pub frame: u64,
    /// Blocks drawn: (content key, block index).
    pub wanted: Vec<(u64, usize)>,
    /// Blocks of the design not drawn this frame, kept on the GPU.
    pub kept: Vec<u64>,
    /// The jumps between runs, dashed (drawn over the stitches).
    pub jumps: Overlay,
    /// Where the last stitch drawn is, for the needle.
    pub last: Option<Pos2>,
}

impl StitchFrames {
    /// Plan drawing the design's stitches into `rect`. `slot` tells designs
    /// apart (0: the document's plan, 1: the plan sent to the machine) and
    /// `generation` changes whenever that design does.
    #[allow(clippy::too_many_arguments)]
    pub fn plan(
        &mut self,
        rect: Rect,
        view: &View,
        d: &Design,
        opt: &DrawOptions,
        slot: usize,
        generation: u64,
        look: &StitchLook,
    ) -> StitchPlan {
        let frame = look.frame;
        if self.keys.len() <= slot {
            self.keys.resize_with(slot + 1, || None);
        }
        let fresh = matches!(&self.keys[slot], Some((g, k)) if *g == generation && k.len() == d.blocks.len());
        if !fresh {
            let satin: HashSet<_> =
                d.satin_columns.iter().map(|&(shape, _, _)| shape).collect();
            let blocks = d.blocks.iter().enumerate().map(|(k, block)| {
                let mut info = block_info(block);
                info.materials = material_spans(
                    block, d.stitch_shapes.get(k).map_or(&[], Vec::as_slice), &satin,
                );
                info
            }).collect();
            self.keys[slot] = Some((generation, blocks));
        }
        let keys: &[BlockInfo] = self.keys[slot]
            .as_ref()
            .map(|(_, k)| k.as_slice())
            .unwrap_or(&[]);

        let s = view.scale as f64 / 10.0;
        let w = (opt.thread_mm * view.scale).max(1.0);
        let lines = opt.view == StitchView::Lines;
        let ppp = look.pixels_per_point;
        let detail = look.detail;
        let fiber_detail = thread_detail(w, ppp);
        let realistic = !lines && look.realistic;
        let clip = look.clip.intersect(rect);
        let pad = w * 0.5 + 2.0 / ppp.max(0.5) + 1.0;
        let point_r = (lines && needle_points(detail, view))
            .then(|| (view.scale * 0.06).clamp(1.2, 2.2));
        // (The needle points are culled with their block.)
        let pad = pad.max(point_r.map_or(0.0, |r| r + 1.5));
        let mut remaining = opt.limit;
        let mut cmds = Vec::with_capacity(d.blocks.len());
        let mut wanted = Vec::with_capacity(d.blocks.len());
        let mut kept = Vec::new();
        let mut last: Option<Pos2> = None;
        let mut jumps: Vec<Shape> = Vec::new();
        let jump_stroke = Stroke::new(1.0, opt.shown(Color32::from_gray(140)));

        for (k, blk) in d.blocks.iter().enumerate() {
            if remaining == 0 {
                kept.push(keys[k].key);
                continue;
            }
            if opt.hides_block(d, k) {
                kept.push(keys[k].key);
                remaining = remaining.saturating_sub(blk.runs.iter().map(|r| r.pts.len()).sum());
                last = None;
                continue;
            }
            // The gesture's transform, when this block is being moved.
            let (m, moved) = match &opt.moving {
                Some((on, m)) if on.get(k).copied().unwrap_or(false) => (*m, true),
                _ => (crate::geom::IDENTITY, false),
            };
            let at = |p: P| view.to_screen(rect, crate::geom::affine_apply(m, p));
            let key = keys[k].key;
            wanted.push((key, k));
            // How much of the block the player shows, and the jumps
            // between its runs (thin dashed lines, drawn as shapes).
            let mut n_segs = 0u32;
            let mut n_pts = 0u32;
            for run in &blk.runs {
                if remaining == 0 {
                    break;
                }
                let n = run.pts.len().min(remaining);
                remaining -= n;
                n_segs += n.saturating_sub(1) as u32;
                n_pts += n as u32;
                if let (Some(a), Some(&b)) = (last, run.pts.first())
                    && opt.show_jumps
                {
                    let b = at(b);
                    if a.distance(b) > 1.0 {
                        dashed_within(&mut jumps, &[a, b], look.clip, jump_stroke, 4.0, 3.0);
                    }
                }
                last = n
                    .checked_sub(1)
                    .and_then(|i| run.pts.get(i))
                    .map(|&p| at(p))
                    .or(last);
            }
            let color = if lines {
                contrasting(blk.color, opt.background)
            } else {
                color32(blk.color)
            };
            let c = color.to_normalized_gamma_f32();
            // Design p → canvas point: C + s·(A·p + t − c), relative to rect.min.
            let cx = (rect.center().x - rect.min.x) as f64;
            let cy = (rect.center().y - rect.min.y) as f64;
            let vc = view.center;
            let through = |m: crate::geom::Affine| Cmd {
                key,
                materials: if realistic && fiber_detail > 0.0 { keys[k].materials.clone() } else { None },
                segs: n_segs,
                pts: n_pts,
                color: c,
                lin: [
                    (s * m[0]) as f32,
                    (s * m[1]) as f32,
                    (s * m[2]) as f32,
                    (s * m[3]) as f32,
                ],
                origin: [
                    (cx + s * (m[4] - vc.x)) as f32,
                    (cy + s * (m[5] - vc.y)) as f32,
                ],
            };
            // (A copy being dragged off: where it was as well, under it.)
            // Culling only affects GPU draw submission, not the player,
            // jumps, order or buffer residency. Test the copy separately.
            let visible = |m| keys[k].visible(view, rect, clip, m, pad);
            if moved && opt.copy && visible(crate::geom::IDENTITY) {
                cmds.push(through(crate::geom::IDENTITY));
            }
            if visible(m) {
                cmds.push(through(m));
            }
        }

        let draw = FrameDraw {
            cmds,
            // (The whole rect's size: the shaders map onto it. egui clamps a
            // callback's viewport to the screen, so a rect running off it
            // would draw squashed; the canvas's never does.)
            size: [rect.width(), rect.height()],
            ppp,
            // (Half a device pixel wider than nominal, as the painter's
            // feathered strokes are.)
            half: if lines {
                0.75 / ppp.max(0.5)
            } else {
                w / 2.0 + 0.5 / ppp.max(0.5)
            },
            shade: !lines && shaded(detail, w),
            realistic,
            fiber_detail,
            point_r,
            fade: opt.fade(),
        };
        let mut overlay = Overlay::default();
        overlay.extend(jumps);
        StitchPlan { draw, frame, wanted, kept, jumps: overlay, last }
    }
}

#[cfg(test)]
mod material_tests {
    use super::*;

    #[test]
    fn culling_keeps_transformed_and_edge_stitches() {
        let block = crate::design::Block {
            color: [0, 0, 0],
            runs: vec![crate::design::Run {
                pts: vec![P::new(-100., -20.), P::new(-90., 20.)],
                trim_before: false,
            }],
        };
        let info = block_info(&block);
        let view = View { center: P::new(0., 0.), scale: 10.0 };
        let rect = Rect::from_min_size(Pos2::ZERO, epaint::vec2(100., 100.));
        assert!(!info.visible(&view, rect, rect, crate::geom::IDENTITY, 3.0));
        let m = [1., 0., 0., 1., 38., 0.];
        assert!(info.visible(&view, rect, rect, m, 3.0), "thread fringe still visible");
        let m = [0., 1., -1., 0., 0., 95.];
        assert!(info.visible(&view, rect, rect, m, 3.0), "rotated block in view");
    }

    #[test]
    fn stitches_still_to_sew_are_faded_by_the_draw_itself() {
        use crate::design::{Block, Run};
        let run = |x: f64| Run { pts: vec![P::new(x, 0.), P::new(x + 20., 0.)], trim_before: true };
        let d = Design {
            blocks: vec![Block { color: [200, 30, 30], runs: vec![run(-60.), run(40.)] }],
            ..Design::default()
        };
        let rect = Rect::from_min_size(Pos2::ZERO, epaint::vec2(400., 400.));
        let view = View { center: P::new(0., 0.), scale: 10.0 };
        let look = StitchLook { frame: 1, pixels_per_point: 1.0, detail: 1.0, clip: rect, realistic: false };
        let plan = |faded| {
            let opt = DrawOptions {
                show_jumps: true, limit: usize::MAX, thread_mm: 0.4, view: StitchView::Thread,
                background: [0, 0, 255], moving: None, copy: false, hidden: None, faded,
            };
            let plan = StitchFrames::default().plan(rect, &view, &d, &opt, 0, 1, &look);
            (plan.draw.fade, plan.draw.cmds[0].color, opt.shown(Color32::from_rgb(255, 0, 0)))
        };
        let (whole, faded) = (plan(false), plan(true));
        assert_eq!(whole.0[3], 0.0);
        assert_eq!(faded.0, [0.0, 0.0, 1.0, FADE]);
        // (The shaders shade the thread's own color, then fade that.)
        assert_eq!(whole.1, faded.1);
        assert_eq!(whole.2, Color32::from_rgb(255, 0, 0));
        assert_eq!(faded.2, Color32::from_rgb(65, 0, 190));
    }

    #[test]
    fn fiber_detail_is_independent_of_broad_lighting() {
        assert_eq!(thread_detail(1.0, 1.0), 0.0);
        assert_eq!(thread_detail(3.0, 1.0), 0.0);
        assert_eq!(thread_detail(4.0, 1.0), 0.0);
        assert_eq!(thread_detail(6.5, 1.0), 0.5);
        assert_eq!(thread_detail(9.0, 1.0), 1.0);
        assert_eq!(thread_detail(2.0, 2.0), 0.0);
    }

    #[test]
    fn compact_coverage_matches_the_interval() {
        // In the Thread view the minimum diameter is one logical point.
        // Include subpixel and short stitches in the pixel-space comparison.
        for half in [0.25_f32, 0.5, 1.0, 2.5, 10.0] {
            for i in -100..=100 {
                let x = i as f32 * 0.13;
                let exact = ((x + 0.5).min(half) - (x - 0.5).max(-half)).clamp(0.0, 1.0);
                let compact = ((half - x.abs() + 0.5).min(2.0 * half)).clamp(0.0, 1.0);
                assert!((exact - compact).abs() < 1e-5);
            }
        }
    }

    #[test]
    fn mixed_material_ranges_follow_sewing_order_and_player_limit() {
        use crate::design::{Block, Run};
        let run = |n| Run { pts: vec![P::default(); n], trim_before: false };
        let block = Block { color: [0, 0, 0], runs: vec![run(6), run(3), run(2)] };
        let owners = vec![vec![(0, 0), (3, 1), (5, 0)], vec![(0, 1)]];
        let satin = HashSet::from([1]);
        let mut cmd = Cmd {
            key: 0, materials: material_spans(&block, &owners, &satin),
            segs: 8, pts: 11, color: [1.; 4], lin: [1., 0., 0., 1.], origin: [0.; 2],
        };
        assert_eq!(cmd.material_ranges(8).collect::<Vec<_>>(),
            vec![(0..2, false), (2..4, true), (4..5, false), (5..7, true), (7..8, false)]);
        assert_eq!(cmd.material_ranges(3).collect::<Vec<_>>(), vec![(0..2, false), (2..3, true)]);
        assert!(cmd.material_ranges(0).next().is_none());
        cmd.materials = None;
        assert_eq!(cmd.material_ranges(8).collect::<Vec<_>>(), vec![(0..8, false)]);
    }

    #[test]
    fn thread_material_has_complete_mip_chain() {
        let data = thread_material(false);
        let [mut w, mut h] = MATERIAL_SIZE;
        let mut size = 0;
        for _ in 0..MATERIAL_LEVELS {
            size += w * h * 2;
            w = (w/2).max(1);
            h = (h/2).max(1);
        }
        assert_eq!(data.len(), size as usize);
        let base = &data[..(MATERIAL_SIZE[0] * MATERIAL_SIZE[1] * 2) as usize];
        assert!(base.chunks_exact(2).any(|p| p[1] == 0));
        assert!(base.chunks_exact(2).any(|p| p[1] == 255));
        let satin = thread_material(true);
        assert_eq!(satin.len(), data.len());
        assert_ne!(satin, data);
    }

    #[test]
    fn fiber_detail_does_not_change_simple_shading() {
        let mut draw = FrameDraw {
            cmds: Vec::new(),
            size: [100.0, 100.0],
            ppp: 1.0,
            half: 2.0,
            shade: true,
            realistic: false,
            fiber_detail: 0.25,
            point_r: None,
            fade: [0.0; 4],
        };
        assert_eq!(draw.detail_or_shade(), 1.0);
        assert_eq!(draw.lighting_or_aa(0.4), 0.4);
        draw.shade = false;
        assert_eq!(draw.detail_or_shade(), 0.0);
        draw.realistic = true;
        assert_eq!(draw.detail_or_shade(), 0.25);
    }
}

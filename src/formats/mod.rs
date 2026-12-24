//! Output formats. PES/PEC/DST share a flat command stream (like pyembroidery's);
//! the Brother Skitch's PEN format is encoded straight from the [`Design`].

pub mod bundle;
pub mod bx;
pub mod charts;
pub mod cse;
pub mod dst;
pub mod jef_data;
pub mod madeira_data;
pub mod more;
pub mod pec_data;
pub mod pen;
pub mod pdf;
pub mod pes;
pub mod plan;
pub mod preview;
pub mod template;
pub mod read;
pub mod repair;
pub mod thread_library;
pub mod worksheet;

use crate::design::Design;
use crate::geom::{Bounds, P};

/// Machine formats ZigZag writes: (extension, description).
pub const MACHINE_FORMATS: [(&str, &str); 7] = [
    ("pes", "PES (Brother, Baby Lock: PE800, PE900, Skitch USB)"),
    ("dst", "DST (Tajima: most commercial machines)"),
    ("exp", "EXP (Melco, Bernina)"),
    ("jef", "JEF (Janome, Elna)"),
    ("vp3", "VP3 (Husqvarna Viking, Pfaff)"),
    ("pec", "PEC (Brother, stitches only)"),
    ("pen", "PEN (Brother Skitch over Bluetooth)"),
];

/// The [`MACHINE_FORMATS`] Export offers. Not PEN: that's what's sent to a
/// Skitch over Bluetooth, and no machine opens it from a USB stick.
pub fn export_formats() -> impl Iterator<Item = (&'static str, &'static str)> {
    MACHINE_FORMATS.into_iter().filter(|f| f.0 != "pen")
}

/// Machine files ZigZag can open.
pub const READABLE_FORMATS: [&str; 8] = ["pes", "pec", "dst", "exp", "jef", "vp3", "zhs", "cse"];

/// The furthest a stitch coordinate may be from the origin, in units
/// (0.1 mm: ±1 m — far past any hoop). Clamped here so the widest a
/// design can be stays inside every writer's fields: PES and PEC write
/// the extent as `i16` (2 × this must fit), and DST's header fields are
/// five digits.
const COORD_LIMIT: f64 = 10_000.0;

/// Files that go beside a machine file of format `ext`, as (extension,
/// bytes): the thread colors (`.inf`) a BERNINA machine reads beside an
/// `.exp`, since EXP has none. (Other machines that read EXP ignore it.)
pub fn companions(d: &Design, ext: &str) -> Vec<(&'static str, Vec<u8>)> {
    match ext.to_ascii_lowercase().as_str() {
        "exp" => vec![("inf", more::write_inf(d))],
        _ => Vec::new(),
    }
}

/// Write a machine file and its [`companions`] beside it (`design.exp`,
/// `design.inf`): the paths written.
pub fn write_file_with(
    d: &Design,
    ext: &str,
    opt: &ExportOptions,
    path: &std::path::Path,
) -> anyhow::Result<Vec<std::path::PathBuf>> {
    let bytes = write_format_with(d, ext, opt)?;
    crate::safe_write::write(path, &bytes)?;
    let mut out = vec![path.to_path_buf()];
    out.extend(write_companions(d, ext, path)?.0);
    Ok(out)
}

/// Write the [`companions`] of the machine file at `path` beside it: the
/// paths written, and those left as they were. One that's there already
/// and isn't ZigZag's own (BERNINA's software's `.inf`, with the real
/// thread names) is left: only the machine file was asked to be replaced.
pub fn write_companions(
    d: &Design,
    ext: &str,
    path: &std::path::Path,
) -> anyhow::Result<(Vec<std::path::PathBuf>, Vec<std::path::PathBuf>)> {
    let (mut written, mut kept) = (Vec::new(), Vec::new());
    for (e, b) in companions(d, ext) {
        let p = path.with_extension(e);
        if keep_companion(&p)? {
            kept.push(p);
        } else {
            crate::safe_write::write(&p, &b)?;
            written.push(p);
        }
    }
    Ok((written, kept))
}

/// Only a missing file or a recognized ZigZag thread chart may be
/// replaced. A read error is not evidence that the file is ours.
fn keep_companion(path: &std::path::Path) -> std::io::Result<bool> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(!more::is_own_inf(&bytes)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

/// The most color blocks a PEC holds (and a PES, which has one inside): it
/// counts the changes between them in one byte.
pub const PEC_COLORS: usize = 256;

/// VP3 stores the number of blocks itself in one byte, including stops.
pub const VP3_COLORS: usize = u8::MAX as usize;

fn color_limit(ext: &str) -> usize {
    if ext.eq_ignore_ascii_case("pes") || ext.eq_ignore_ascii_case("pec") {
        PEC_COLORS
    } else if ext.eq_ignore_ascii_case("vp3") {
        VP3_COLORS
    } else {
        usize::MAX
    }
}

/// Whether a file of format `ext` can hold all of `d`'s color blocks, a
/// stop in the same thread counting as one.
pub fn holds_colors(d: &Design, ext: &str) -> bool {
    d.blocks.len() <= color_limit(ext)
}

fn check_colors(ext: &str, count: usize) -> anyhow::Result<()> {
    let max = color_limit(ext);
    anyhow::ensure!(
        count <= max,
        "{} supports up to {max} color blocks including stops. This design has {count}.",
        ext.to_ascii_uppercase()
    );
    Ok(())
}

/// A file with nothing to sew isn't written: with no stitches it has no
/// end mark either, and reads back as damaged or as something else.
fn check_stitches(d: &Design) -> anyhow::Result<()> {
    anyhow::ensure!(d.stitch_count() > 0, "there are no stitches to export");
    Ok(())
}

/// Encode a design in the machine format for `ext` (no preview formats),
/// with the usual locks and no shortest stitch.
pub fn write_format(d: &Design, ext: &str) -> anyhow::Result<Vec<u8>> {
    write_format_with(d, ext, &ExportOptions::default())
}

/// [`write_format`] with a document's export settings. (The Skitch's PEN
/// stream has locks of its own, matched to Brother's app: `opt` isn't for it.)
pub fn write_format_with(d: &Design, ext: &str, opt: &ExportOptions) -> anyhow::Result<Vec<u8>> {
    if ext.eq_ignore_ascii_case("pen") {
        check_stitches(d)?;
        return Ok(pen::encode(d).bytes);
    }
    write_format_checked(d, ext, opt, |_| Ok(()))
}

/// Encode a command-stream format after checking the exact commands
/// that will be written, including rounding and locks. PEN has its own
/// encoder and does not use this stream.
pub fn write_format_checked(
    d: &Design,
    ext: &str,
    opt: &ExportOptions,
    check: impl FnOnce(&[Cmd]) -> anyhow::Result<()>,
) -> anyhow::Result<Vec<u8>> {
    let ext = ext.to_ascii_lowercase();
    check_stitches(d)?;
    check_colors(&ext, d.blocks.len())?;
    let Some(step) = max_step(&ext) else {
        anyhow::bail!("unknown machine format '.{ext}' (use pes, dst, exp, jef, vp3 or pec)");
    };
    let cmds = commands(d, &StreamOptions::new(opt, step));
    check(&cmds)?;
    Ok(match ext.as_str() {
        "pes" => pes::pes_file_from_stream(d, &cmds)?,
        "pec" => pes::pec_file_from_stream(d, &cmds),
        "dst" => dst::dst_from_stream(&d.name, &cmds),
        "exp" => more::exp_from_stream(&cmds),
        "jef" => more::jef_from_stream(d, &cmds),
        "vp3" => more::vp3_from_stream(d, &cmds)?,
        _ => unreachable!("format with a max_step but no writer"),
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Stitch,
    Jump,
    Trim,
    ColorChange,
    End,
}

/// One machine command at an absolute position (integer embroidery units).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cmd {
    pub x: f64,
    pub y: f64,
    pub op: Op,
}

/// How the thread is locked where sewing starts and before it's cut.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LockStyle {
    /// No lock stitches (the machine, or the design's own, hold the thread).
    None,
    /// Back and forth along the line of sewing.
    Back,
    /// Round a small triangle.
    Triangle,
}

impl LockStyle {
    pub fn name(self) -> &'static str {
        match self {
            LockStyle::None => "none",
            LockStyle::Back => "back",
            LockStyle::Triangle => "triangle",
        }
    }
    pub fn parse(s: &str) -> Option<LockStyle> {
        match s.trim().to_ascii_lowercase().as_str() {
            "none" | "off" => Some(LockStyle::None),
            "back" | "back-and-forth" | "backtack" => Some(LockStyle::Back),
            "triangle" => Some(LockStyle::Triangle),
            _ => None,
        }
    }
    /// Stitches in one lap: out and back, or round the triangle.
    fn lap(self) -> u32 {
        match self {
            LockStyle::Triangle => 3,
            _ => 2,
        }
    }
}

/// Lock (tie-in and tie-off) stitches: their shape, length and number.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lock {
    pub style: LockStyle,
    /// How long each lock stitch is, mm.
    pub len_mm: f64,
    /// How many stitches: whole laps, so the lock ends where it began
    /// (twos back and forth, threes round a triangle).
    pub count: u32,
}

impl Default for Lock {
    /// What ZigZag has always sewn: four 0.4 mm stitches back and forth.
    fn default() -> Self {
        Lock {
            style: LockStyle::Back,
            len_mm: 0.4,
            count: 4,
        }
    }
}

impl Lock {
    /// The lengths a lock stitch can have, mm.
    pub const LEN_MM: std::ops::RangeInclusive<f64> = 0.2..=2.0;
    /// The most stitches in a lock.
    pub const MAX_COUNT: u32 = 12;

    /// A lock with its length in range and its stitches in whole laps
    /// (rounded up).
    pub fn new(style: LockStyle, len_mm: f64, count: u32) -> Lock {
        let lap = style.lap();
        Lock {
            style,
            len_mm: if len_mm.is_finite() {
                len_mm.clamp(*Self::LEN_MM.start(), *Self::LEN_MM.end())
            } else {
                Lock::default().len_mm
            },
            count: (count.clamp(lap, Self::MAX_COUNT).div_ceil(lap) * lap).min(Self::MAX_COUNT),
        }
    }

    /// As files write it: `none`, or `back:0.4:4` (style, mm, stitches).
    pub fn format(&self) -> String {
        match self.style {
            LockStyle::None => "none".into(),
            s => format!(
                "{}:{}:{}",
                s.name(),
                crate::params::fmt_num(self.len_mm),
                self.count
            ),
        }
    }

    /// [`Lock::format`]'s inverse; a style alone takes the usual length and
    /// number.
    pub fn parse(v: &str) -> Option<Lock> {
        let mut parts = v.split(':');
        let style = LockStyle::parse(parts.next()?)?;
        let d = Lock::default();
        let len = match parts.next() {
            Some(l) => l.parse().ok()?,
            None => d.len_mm,
        };
        let count = match parts.next() {
            Some(c) => c.parse().ok()?,
            None => style.lap() * 2,
        };
        Some(Lock::new(style, len, count))
    }
}

/// What a document says about the machine file, whatever its format.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ExportOptions {
    pub lock: Lock,
    /// No stitch in the file is shorter than this, units (0: any length).
    /// The plan already keeps to it; rounding to the file's whole units can
    /// still shorten a stitch, and those are merged here.
    pub min_stitch: f64,
}

#[derive(Clone, Debug)]
pub struct StreamOptions {
    /// Lock stitches where sewing starts, and before trims and color changes.
    pub lock: Lock,
    /// No stitch shorter than this, units (see [`ExportOptions`]).
    pub min_stitch: f64,
    /// Longest single stitch or jump the format can encode, units.
    pub max_step: f64,
}

impl StreamOptions {
    pub fn new(opt: &ExportOptions, max_step: f64) -> StreamOptions {
        StreamOptions {
            lock: opt.lock,
            min_stitch: opt.min_stitch,
            max_step,
        }
    }
}

/// The needle points of a lock at `at` (whole units), lying along `dir`:
/// each lap leaves `at` and comes back to it. No lock stitch is shorter
/// than the shortest allowed: the lock is at least that long, and where
/// rounding to whole units shortens a side, a unit longer until none is.
fn lock_points(at: P, dir: P, opt: &StreamOptions) -> Vec<P> {
    let r = |p: P| P::new(p.x.round(), p.y.round());
    if opt.lock.style == LockStyle::None {
        return Vec::new();
    }
    // The triangle's second corner: `dir` turned a sixth of a turn.
    let (s, c) = std::f64::consts::FRAC_PI_3.sin_cos();
    let side = P::new(dir.x * c - dir.y * s, dir.x * s + dir.y * c);
    let mut len = (opt.lock.len_mm * 10.0).max(opt.min_stitch);
    let lap = loop {
        let lap = match opt.lock.style {
            LockStyle::Triangle => vec![r(at + dir * len), r(at + side * len), at],
            _ => vec![r(at + dir * len), at],
        };
        let shortest = (0..lap.len())
            .map(|i| lap[i].dist(lap[(i + lap.len() - 1) % lap.len()]))
            .fold(f64::INFINITY, f64::min);
        if shortest >= opt.min_stitch || len > 60.0 {
            break lap;
        }
        len += 1.0;
    };
    lap.iter()
        .cycle()
        .take(opt.lock.count as usize)
        .copied()
        .collect()
}

/// Whether a run's needle points `pts` (from its first, or from its last
/// back) already begin with a lock: a few stitches that stay about as near
/// the first point as `lock`'s would and come back to it, over the same two
/// or three spots. (A dot or a tiny loop drawn that small is no lock, and
/// gets one.) A machine file opened again has the locks it was written
/// with, and another on top each time it was exported piled them up.
fn locked_already(mut pts: impl Iterator<Item = P>, lock: &Lock) -> bool {
    let Some(at) = pts.next() else { return false };
    let reach = (lock.len_mm * 10.0 + 2.0).max(8.0);
    let mut last = at;
    let mut sewn = 0;
    let mut spots = vec![at];
    for q in pts.filter(|q| q.x.is_finite() && q.y.is_finite()) {
        if q.dist(at) > reach || sewn >= Lock::MAX_COUNT {
            return false;
        }
        if q == last {
            continue;
        }
        last = q;
        sewn += 1;
        if spots.iter().all(|s| s.dist(q) > 1.0) {
            spots.push(q);
            if spots.len() > 3 {
                return false;
            }
        }
        if sewn >= lock.count.min(3) && q.dist(at) <= 1.0 {
            return true;
        }
    }
    false
}

/// Where a stitch from `cur` (rounded to whole units; `cur_raw` before
/// that) to `raw` goes, given `q`, `raw` rounded: `q`, unless rounding made
/// a stitch at least `min` long as planned shorter than that; then the
/// whole unit within two of `q` nearest `raw` that keeps it `min` long
/// (two tenths of a millimetre off at most; failing that, `q`, and the
/// stitch is joined to the next). So a file has no stitch shorter than the
/// plan's shortest that the plan didn't.
pub(crate) fn round_keeping(cur: P, cur_raw: P, q: P, raw: P, min: f64) -> P {
    if min <= 0.0 || q.dist(cur) >= min || raw.dist(cur_raw) < min - 1e-3 {
        return q;
    }
    let mut best: Option<P> = None;
    for dx in [-2.0, -1.0, 0.0, 1.0, 2.0] {
        for dy in [-2.0, -1.0, 0.0, 1.0, 2.0] {
            let c = q + P::new(dx, dy);
            if c.dist(cur) >= min && best.is_none_or(|b| c.dist(raw) < b.dist(raw)) {
                best = Some(c);
            }
        }
    }
    best.unwrap_or(q)
}

/// Flatten a design into a command stream: jump to each run, tie in, stitch,
/// tie off, trim. Coordinates are rounded to whole units.
pub fn commands(d: &Design, opt: &StreamOptions) -> Vec<Cmd> {
    build_commands(d, opt, None)
}

/// [`commands`], and for each command the input shape it's for
/// ([`Design::stitch_shapes`]): a shape's stitches, the locks and the jump
/// that begin them and the lock and cut that end them. `None` for a change
/// of thread, the end, and a design that doesn't say.
pub fn commands_owned(d: &Design, opt: &StreamOptions) -> (Vec<Cmd>, Vec<Option<usize>>) {
    let mut owners = Vec::new();
    let cmds = build_commands(d, opt, Some(&mut owners));
    (cmds, owners)
}

/// How big `b` (design units) is in a machine file, in mm: its corners on
/// the writer's grid, as the file checker measures it. The size a file
/// just opened is given its hoop by, so the app and the checker agree.
pub fn size_on_grid_mm(b: Bounds) -> (f64, f64) {
    if b.is_empty() {
        return (0.0, 0.0);
    }
    let (min, max) = (machine_point(b.min), machine_point(b.max));
    ((max.x - min.x) / 10.0, (max.y - min.y) / 10.0)
}

// The command stream and the checker's hoop measurement use the same grid.
fn machine_point(p: P) -> P {
    P::new(
        // (Plus nothing: a minus zero is zero.)
        p.x.round().clamp(-COORD_LIMIT, COORD_LIMIT) + 0.0,
        p.y.round().clamp(-COORD_LIMIT, COORD_LIMIT) + 0.0,
    )
}

// Most writers only need the commands. Keep a parallel ownership table
// only for callers that will use it.
fn build_commands(
    d: &Design,
    opt: &StreamOptions,
    mut owners: Option<&mut Vec<Option<usize>>>,
) -> Vec<Cmd> {
    let est = d.stitch_count().saturating_add(d.blocks.len() * 16);
    if let Some(v) = &mut owners {
        v.reserve(est);
    }
    let owners_needed = owners.is_some();
    let mut mark = |len, owner| {
        if let Some(v) = &mut owners {
            v.resize(len, owner);
        }
    };
    // The shape the last stitches were for.
    let mut owner: Option<usize> = None;
    let mut out: Vec<Cmd> = Vec::with_capacity(est);
    // Coordinates are rounded to whole units and clamped to what the
    // writers can still encode; a non-finite one is skipped rather than
    // stitched to the origin: a malformed design can't make the splitter
    // allocate or loop without bound, wrap a writer's fields, or draw a
    // line to the hoop's centre.
    let r = |p: P| (p.x.is_finite() && p.y.is_finite()).then(|| machine_point(p));
    let mut pos: Option<P> = None;
    // Normalize only when tying off, once per cut instead of once per stitch.
    let mut prev_dir = P::new(1.0, 0.0);
    // Whether the stitches so far end in a lock of their own.
    let mut locked = false;

    // Both endpoints are on the integer grid. A fractional limit permits
    // only its whole-unit part. Below one unit no movement is possible,
    // however many pieces we try. A stationary jump is still representable.
    let step = opt.max_step.floor();
    let push_line = |out: &mut Vec<Cmd>, from: P, to: P, op: Op| -> bool {
        let d = to - from;
        let distance = d.x.abs().max(d.y.abs());
        if distance <= step {
            out.push(Cmd { x: to.x, y: to.y, op });
            return true;
        }
        if !step.is_finite() || step < 1.0 {
            return false;
        }
        // At most 2 * COORD_LIMIT pieces. Rounding evenly spaced points
        // on each axis gives steps of floor(delta/n) or ceil(delta/n).
        let n = (distance / step).ceil() as usize;
        out.extend((1..=n).map(|i| {
            let q = machine_point(from.lerp(to, i as f64 / n as f64));
            Cmd { x: q.x, y: q.y, op }
        }));
        true
    };
    let tie = |out: &mut Vec<Cmd>, at: P, dir: P| {
        for q in lock_points(at, dir, opt) {
            out.push(Cmd {
                x: q.x,
                y: q.y,
                op: Op::Stitch,
            });
        }
    };

    for (bi, blk) in d.blocks.iter().enumerate() {
        if bi > 0
            && let Some(p) = pos
        {
            if !locked {
                tie(&mut out, p, prev_dir.norm());
            }
            out.push(Cmd {
                x: p.x,
                y: p.y,
                op: Op::Trim,
            });
            mark(out.len(), owner);
            out.push(Cmd {
                x: p.x,
                y: p.y,
                op: Op::ColorChange,
            });
            mark(out.len(), None);
        }
        for (ri, run) in blk.runs.iter().enumerate() {
            if run.pts.is_empty() {
                continue;
            }
            // Non-finite points are skipped, keeping each point's index
            // for the ownership spans below.
            let mut pts = run.pts.iter().enumerate()
                .filter_map(|(k, &q)| r(q).map(|q| (k, q)));
            let Some((first, start)) = pts.next() else { continue };
            if ri > 0
                && run.trim_before
                && let Some(p) = pos
            {
                if !locked {
                    tie(&mut out, p, prev_dir.norm());
                }
                out.push(Cmd {
                    x: p.x,
                    y: p.y,
                    op: Op::Trim,
                });
                mark(out.len(), owner);
            } else if ri > 0
                && d.tie_before_jump(bi, ri)
                && let Some(p) = pos
                && p != start
            {
                // A jump left uncut (an object's `join=jump`): tied off
                // before it as before a cut, so the loose thread can be
                // snipped by hand. (A machine file read back keeps its
                // own: it's sewn as it was.)
                if !locked {
                    tie(&mut out, p, prev_dir.norm());
                }
                mark(out.len(), owner);
            }
            // Whose stitches these are, from each point of the run on.
            let spans: &[(usize, usize)] = d
                .stitch_shapes
                .get(bi)
                .and_then(|b| b.get(ri))
                .map_or(&[], |s| s.as_slice());
            let mut span = 0;
            while owners_needed && spans.get(span + 1).is_some_and(|s| s.0 <= first) {
                span += 1;
            }
            owner = spans.get(span).map(|s| s.1);
            // Skip the run if the initial jump cannot be represented.
            let reached = match pos {
                // Machines start at the origin; the first move is a jump from there.
                None => push_line(&mut out, P::default(), start, Op::Jump),
                Some(p) if p != start => push_line(&mut out, p, start, Op::Jump),
                _ => true,
            };
            if !reached {
                continue;
            }
            out.push(Cmd {
                x: start.x,
                y: start.y,
                op: Op::Stitch,
            });
            mark(out.len(), owner);
            let first_dir = pts
                .clone()
                .map(|(_, q)| q - start)
                .find(|v| v.len() > 0.5)
                .map(|v| v.norm())
                .unwrap_or(P::new(1.0, 0.0));
            if !locked_already(run.pts.iter().filter_map(|&q| r(q)), &opt.lock) {
                tie(&mut out, start, first_dir);
            }
            mark(out.len(), owner);
            let mut cur = start;
            // (Where `cur` was planned, before rounding.)
            let mut cur_raw = run.pts[first];
            for (k, q) in pts {
                while owners_needed && spans.get(span + 1).is_some_and(|s| s.0 <= k) {
                    span += 1;
                    owner = Some(spans[span].1);
                }
                // A stitch long enough as planned that rounding to whole
                // units made too short: the point rounded to the whole
                // unit beside it nearest where it was that keeps it long
                // enough (a tenth of a millimetre off at most).
                // The iterator already rounded and clamped q. Only a short
                // step can need a correction (and another clamp).
                let q = if opt.min_stitch > 0.0 && !q.at_least(cur, opt.min_stitch) {
                    let fixed = machine_point(round_keeping(cur, cur_raw, q, run.pts[k], opt.min_stitch));
                    if fixed == cur || fixed.dist(cur) < opt.min_stitch {
                        continue;
                    }
                    fixed
                } else if q == cur {
                    continue;
                } else {
                    q
                };
                // (An unrepresentable move is skipped: `cur` stays where
                // the stream actually is, so the next point still stitches
                // from a place the file reached.)
                if push_line(&mut out, cur, q, Op::Stitch) {
                    prev_dir = cur - q;
                    cur = q;
                    cur_raw = run.pts[k];
                }
                mark(out.len(), owner);
            }
            pos = Some(cur);
            locked = locked_already(run.pts.iter().rev().filter_map(|&q| r(q)), &opt.lock);
        }
    }
    if let Some(p) = pos {
        if !locked {
            tie(&mut out, p, prev_dir.norm());
        }
        out.push(Cmd {
            x: p.x,
            y: p.y,
            op: Op::Trim,
        });
        mark(out.len(), owner);
        out.push(Cmd {
            x: p.x,
            y: p.y,
            op: Op::End,
        });
        mark(out.len(), None);
    }
    out
}

/// The longest stitch a machine format holds, mm, where it has a limit
/// ZigZag knows: the machine's longest stitch for the checks.
pub fn longest_stitch_mm(ext: &str) -> Option<f64> {
    max_step(ext).map(|u| u / 10.0)
}

/// The longest step a machine format's records hold, units: what its
/// writer splits longer stitches and jumps to. `None` for a format that
/// isn't written from the command stream.
fn max_step(ext: &str) -> Option<f64> {
    match ext.to_ascii_lowercase().as_str() {
        "dst" => Some(121.0),
        "pes" | "pec" => Some(120.0),
        "exp" | "jef" => Some(127.0),
        "vp3" => Some(255.0),
        _ => None,
    }
}

/// A run of commands for one object in a written file.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OwnedRange {
    /// The first and last command, counting every command (stitch, jump,
    /// trim, change of thread, end) from 0 in the order written.
    pub first: usize,
    pub last: usize,
    /// The same counting only stitches (needle points), if it has any.
    pub stitches: Option<(usize, usize)>,
    /// The input shape, or `None` (a change of thread, the end).
    pub shape: Option<usize>,
    /// Where the first command is, units.
    pub at: P,
}

/// Which object each command of the `ext` file for `d` is for, as runs of
/// commands for one object: what a checker needs to name the shape behind
/// a stitch. `None` for a format that isn't written from the command
/// stream (the Skitch's PEN).
pub fn object_ranges(d: &Design, ext: &str, opt: &ExportOptions) -> Option<Vec<OwnedRange>> {
    let (cmds, owners) = commands_owned(d, &StreamOptions::new(opt, max_step(ext)?));
    let mut out: Vec<OwnedRange> = Vec::new();
    let mut stitch = 0;
    for (k, (c, &shape)) in cmds.iter().zip(&owners).enumerate() {
        let is_stitch = c.op == Op::Stitch;
        match out.last_mut() {
            Some(r) if r.shape == shape => {
                r.last = k;
                if is_stitch {
                    r.stitches = Some((r.stitches.map_or(stitch, |s| s.0), stitch));
                }
            }
            _ => out.push(OwnedRange {
                first: k,
                last: k,
                stitches: is_stitch.then_some((stitch, stitch)),
                shape,
                at: P::new(c.x, c.y),
            }),
        }
        stitch += is_stitch as usize;
    }
    Some(out)
}

/// The outline of the needle positions as written, in mm. Jumps and trims
/// don't pierce the fabric. Locks and rounded intermediate stitches do.
pub fn sewn_hull_mm(cmds: &[Cmd]) -> Vec<(f64, f64)> {
    crate::hoop::hull(cmds.iter().filter(|c| c.op == Op::Stitch).map(|c| (c.x / 10.0, c.y / 10.0)).collect())
}

/// Bounds over every command position (pyembroidery's `pattern.bounds()`).
pub fn stream_bounds(cmds: &[Cmd]) -> Bounds {
    let mut b = Bounds::empty();
    for c in cmds {
        b.add(P::new(c.x, c.y));
    }
    if b.is_empty() {
        b.add(P::default());
    }
    b
}

/// Convert sRGB `[r, g, b]` to CIE Lab (D65).
pub fn rgb_to_lab(c: [u8; 3]) -> [f64; 3] {
    let lin = |v: u8| {
        let v = v as f64 / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    let (r, g, b) = (lin(c[0]), lin(c[1]), lin(c[2]));
    let x = (0.4124 * r + 0.3576 * g + 0.1805 * b) / 0.95047;
    let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let z = (0.0193 * r + 0.1192 * g + 0.9505 * b) / 1.08883;
    let f = |t: f64| {
        if t > 0.008856 {
            t.cbrt()
        } else {
            7.787 * t + 16.0 / 116.0
        }
    };
    let (fx, fy, fz) = (f(x), f(y), f(z));
    [116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz)]
}

/// Red-mean color distance, identical to pyembroidery's `color_distance_red_mean`.
/// How different two colors look (CIEDE2000 ΔE), for naming and matching
/// threads. CIE76 sent saturated blues to purple. Machine palettes keep
/// `color_distance`, which other software matches.
pub fn perceptual_distance(a: [u8; 3], b: [u8; 3]) -> f64 {
    delta_e2000(rgb_to_lab(a), rgb_to_lab(b))
}

/// CIEDE2000 colour difference (kL = kC = kH = 1), after VectorCraft's
/// `cms::lab::delta_e2000` (MIT OR Apache-2.0).
pub fn delta_e2000(x: [f64; 3], y: [f64; 3]) -> f64 {
    let ([l1, a1, b1], [l2, a2, b2]) = (x, y);
    let (c1, c2) = (a1.hypot(b1), a2.hypot(b2));
    let cm = (c1 + c2) / 2.0;
    let g = 0.5 * (1.0 - (cm.powi(7) / (cm.powi(7) + 25f64.powi(7))).sqrt());
    let (a1p, a2p) = (a1 * (1.0 + g), a2 * (1.0 + g));
    let (c1p, c2p) = (a1p.hypot(b1), a2p.hypot(b2));
    let hp = |b: f64, a: f64| {
        if b == 0.0 && a == 0.0 {
            0.0
        } else {
            b.atan2(a).to_degrees().rem_euclid(360.0)
        }
    };
    let (h1p, h2p) = (hp(b1, a1p), hp(b2, a2p));
    let (dlp, dcp) = (l2 - l1, c2p - c1p);
    let dhp = if c1p * c2p == 0.0 {
        0.0
    } else if (h2p - h1p).abs() <= 180.0 {
        h2p - h1p
    } else if h2p - h1p > 180.0 {
        h2p - h1p - 360.0
    } else {
        h2p - h1p + 360.0
    };
    let dhp_big = 2.0 * (c1p * c2p).sqrt() * (dhp.to_radians() / 2.0).sin();
    let lpm = (l1 + l2) / 2.0;
    let cpm = (c1p + c2p) / 2.0;
    let hpm = if c1p * c2p == 0.0 {
        h1p + h2p
    } else if (h1p - h2p).abs() <= 180.0 {
        (h1p + h2p) / 2.0
    } else if h1p + h2p < 360.0 {
        (h1p + h2p + 360.0) / 2.0
    } else {
        (h1p + h2p - 360.0) / 2.0
    };
    let t = 1.0 - 0.17 * (hpm - 30.0).to_radians().cos()
        + 0.24 * (2.0 * hpm).to_radians().cos()
        + 0.32 * (3.0 * hpm + 6.0).to_radians().cos()
        - 0.20 * (4.0 * hpm - 63.0).to_radians().cos();
    let dtheta = 30.0 * (-((hpm - 275.0) / 25.0).powi(2)).exp();
    let rc = 2.0 * (cpm.powi(7) / (cpm.powi(7) + 25f64.powi(7))).sqrt();
    let sl = 1.0 + 0.015 * (lpm - 50.0).powi(2) / (20.0 + (lpm - 50.0).powi(2)).sqrt();
    let sc = 1.0 + 0.045 * cpm;
    let sh = 1.0 + 0.015 * cpm * t;
    let rt = -(2.0 * dtheta).to_radians().sin() * rc;
    let v = (dlp / sl).powi(2)
        + (dcp / sc).powi(2)
        + (dhp_big / sh).powi(2)
        + rt * (dcp / sc) * (dhp_big / sh);
    v.max(0.0).sqrt()
}

pub fn color_distance(a: [u8; 3], b: [u8; 3]) -> i64 {
    let (r1, g1, b1) = (a[0] as i64, a[1] as i64, a[2] as i64);
    let (r2, g2, b2) = (b[0] as i64, b[1] as i64, b[2] as i64);
    let red_mean = ((r1 + r2) as f64 / 2.0).round_ties_even() as i64;
    let (r, g, bl) = (r1 - r2, g1 - g2, b1 - b2);
    (((512 + red_mean) * r * r) >> 8) + 4 * g * g + (((767 - red_mean) * bl * bl) >> 8)
}

/// Index of the nearest color in `palette` (skipping `None`); ties go to the later index.
pub fn nearest_index(color: [u8; 3], palette: &[Option<[u8; 3]>]) -> Option<usize> {
    let mut best = None;
    let mut best_d = i64::MAX;
    for (i, c) in palette.iter().enumerate() {
        if let Some(c) = c {
            let d = color_distance(color, *c);
            if d <= best_d {
                best_d = d;
                best = Some(i);
            }
        }
    }
    best
}

pub fn pec_palette() -> Vec<Option<[u8; 3]>> {
    pec_data::PEC_PALETTE
        .iter()
        .enumerate()
        .map(|(i, &(r, g, b, _))| if i == 0 { None } else { Some([r, g, b]) })
        .collect()
}

#[cfg(test)]
mod lock_tests {
    use super::*;
    use crate::design::{Block, Run};

    /// A design with nothing to sew isn't written, in any format: the file
    /// had no end mark, and read back as damaged.
    #[test]
    fn a_design_with_no_stitches_isnt_exported() {
        let bare = Block { color: [255, 0, 0], runs: vec![Run { pts: Vec::new(), trim_before: true }] };
        for d in [Design::default(), Design { blocks: vec![bare], ..Default::default() }] {
            for (ext, _) in MACHINE_FORMATS {
                let e = write_format(&d, ext).unwrap_err();
                assert_eq!(e.to_string(), "there are no stitches to export", "{ext}");
            }
        }
    }

    #[test]
    fn checked_bounds_match_encoded_stitches_across_color_changes() {
        // Odd extents put the VP3 center halfway between needle positions.
        let block = |color, pts| Block {
            color,
            runs: vec![Run { pts, trim_before: true }],
        };
        let d = Design {
            blocks: vec![
                block([255, 0, 0], vec![P::new(-51., -51.), P::new(-11., -11.)]),
                block([0, 0, 255], vec![P::new(10., 10.), P::new(50., 50.)]),
            ],
            ..Default::default()
        };
        for ext in ["pes", "pec", "dst", "exp", "jef", "vp3"] {
            for style in [LockStyle::None, LockStyle::Back, LockStyle::Triangle] {
                let opt = ExportOptions { lock: Lock::new(style, 0.4, 3), min_stitch: 3.0 };
                let mut checked = Bounds::empty();
                let bytes = write_format_checked(&d, ext, &opt, |cmds| {
                    for c in cmds.iter().filter(|c| c.op == Op::Stitch) {
                        checked.add(P::new(c.x, c.y));
                    }
                    Ok(())
                }).unwrap();
                let file = read::read_stitch_file(&bytes, ext).unwrap();
                assert!(!file.incomplete, "{ext} {style:?}");
                let mut actual = Bounds::empty();
                for &p in file.blocks.iter().flat_map(|b| &b.runs).flatten() {
                    actual.add(p);
                }
                assert_eq!(
                    (actual.width(), actual.height()),
                    (checked.width(), checked.height()),
                    "{ext} {style:?}"
                );
            }
        }
    }

    /// A stitch planned as long as the shortest, or longer, is never made
    /// shorter by rounding to whole units: not in a machine file, and not
    /// in what's sent to a Skitch. (Diagonal stitches of 0.30 to 0.32 mm
    /// from points off the grid round, the plain way, to 0.28 mm.)
    #[test]
    fn rounding_never_makes_a_stitch_short() {
        let mut pts = vec![P::new(0.0, 0.0)];
        for k in 1..200 {
            let a = k as f64 * 0.37;
            let step = 3.02 + (k % 3) as f64 * 0.1;
            let last = *pts.last().unwrap();
            pts.push(last + P::new(a.cos(), a.sin()) * step + P::new(0.013, 0.0));
        }
        let d = Design {
            blocks: vec![Block { color: [0; 3], runs: vec![Run { pts: pts.clone(), trim_before: false }] }],
            ..Default::default()
        };
        // (Some would round short the plain way.)
        let r = |p: &P| P::new(p.x.round(), p.y.round());
        assert!(pts.windows(2).any(|w| r(&w[0]).dist(r(&w[1])) < 3.0));
        let opt = StreamOptions { lock: Lock { style: LockStyle::None, ..Lock::default() }, min_stitch: 3.0, max_step: 121.0 };
        let cmds = commands(&d, &opt);
        let st: Vec<P> = cmds.iter().filter(|c| c.op == Op::Stitch).map(|c| P::new(c.x, c.y)).collect();
        let shortest = st.windows(2).map(|w| w[0].dist(w[1])).fold(f64::INFINITY, f64::min);
        assert!(shortest >= 3.0, "a {shortest} stitch in the file");
        // None left out: as many stitches as were planned.
        assert_eq!(st.len(), pts.len());
        let pen = pen::stitches(&d);
        let shortest = pen.windows(2).map(|w| P::new(w[0].x, w[0].y).dist(P::new(w[1].x, w[1].y))).fold(f64::INFINITY, f64::min);
        assert!(shortest >= 3.0, "a {shortest} stitch to the Skitch");
        assert_eq!(pen.len(), pts.len());
    }

    /// Two runs with a cut between them, the first sewn in direction `dir`.
    fn two_runs(dir: P) -> Design {
        let a: Vec<P> = (0..5).map(|k| dir * (k as f64 * 25.0)).collect();
        let b: Vec<P> = (0..5).map(|k| P::new(300.0, k as f64 * 25.0)).collect();
        Design {
            blocks: vec![Block {
                color: [0, 0, 0],
                runs: vec![
                    Run {
                        pts: a,
                        trim_before: false,
                    },
                    Run {
                        pts: b,
                        trim_before: true,
                    },
                ],
            }],
            ..Default::default()
        }
    }

    fn stitch_lengths(cmds: &[Cmd]) -> Vec<f64> {
        cmds.windows(2)
            .filter(|w| w[0].op == Op::Stitch && w[1].op == Op::Stitch)
            .map(|w| P::new(w[0].x, w[0].y).dist(P::new(w[1].x, w[1].y)))
            .collect()
    }

    fn stream(d: &Design, lock: Lock, min_stitch: f64) -> Vec<Cmd> {
        commands(
            d,
            &StreamOptions {
                lock,
                min_stitch,
                max_step: 121.0,
            },
        )
    }

    #[test]
    fn a_lock_is_written_and_read_back_in_whole_laps() {
        assert_eq!(Lock::default().format(), "back:0.4:4");
        for l in [
            Lock::default(),
            Lock::new(LockStyle::Triangle, 0.55, 6),
            Lock::new(LockStyle::None, 0.4, 4),
        ] {
            let back = Lock::parse(&l.format()).unwrap();
            assert_eq!(back.style, l.style);
            if l.style != LockStyle::None {
                assert_eq!(back, l);
            }
        }
        // Stitches come in whole laps (rounded up), within limits.
        assert_eq!(Lock::new(LockStyle::Back, 0.4, 3).count, 4);
        assert_eq!(Lock::new(LockStyle::Triangle, 0.4, 4).count, 6);
        assert_eq!(Lock::new(LockStyle::Triangle, 0.4, 1).count, 3);
        assert_eq!(Lock::new(LockStyle::Back, 0.4, 99).count, 12);
        assert_eq!(Lock::new(LockStyle::Back, 9.0, 2).len_mm, 2.0);
        // A style alone takes the usual length and two laps.
        assert_eq!(Lock::parse("back"), Some(Lock::default()));
        assert_eq!(
            Lock::parse("triangle"),
            Some(Lock::new(LockStyle::Triangle, 0.4, 6))
        );
        assert_eq!(Lock::parse("zigzag"), None);
        assert_eq!(Lock::parse("back:long:4"), None);
    }

    #[test]
    fn the_usual_lock_is_what_it_always_was() {
        let d = two_runs(P::new(1.0, 0.0));
        let cmds = stream(&d, Lock::default(), 0.0);
        // Tie-in at the start: out 0.4 mm along the run and back, twice.
        let at: Vec<(f64, f64)> = cmds[1..6].iter().map(|c| (c.x, c.y)).collect();
        assert_eq!(
            at,
            [(0.0, 0.0), (4.0, 0.0), (0.0, 0.0), (4.0, 0.0), (0.0, 0.0)]
        );
        // 4 lock stitches at each of: start, before the cut, after it, end.
        let n = |cmds: &[Cmd]| cmds.iter().filter(|c| c.op == Op::Stitch).count();
        assert_eq!(n(&cmds), 10 + 4 * 4);
        // No locks: only the runs' own stitches.
        let none = stream(&d, Lock::new(LockStyle::None, 0.4, 4), 0.0);
        assert_eq!(n(&none), 10);
        assert_eq!(
            none.iter().filter(|c| c.op == Op::Trim).count(),
            cmds.iter().filter(|c| c.op == Op::Trim).count()
        );
    }

    #[test]
    fn a_triangle_lock_goes_round_and_comes_back() {
        let d = two_runs(P::new(1.0, 0.0));
        let cmds = stream(&d, Lock::new(LockStyle::Triangle, 0.6, 3), 0.0);
        let at: Vec<(f64, f64)> = cmds[1..5].iter().map(|c| (c.x, c.y)).collect();
        assert_eq!(at, [(0.0, 0.0), (6.0, 0.0), (3.0, 5.0), (0.0, 0.0)]);
        assert_eq!(
            cmds.iter().filter(|c| c.op == Op::Stitch).count(),
            10 + 4 * 3
        );
    }

    #[test]
    fn no_lock_stitch_is_shorter_than_the_shortest_stitch() {
        // Whichever way the run goes: rounding a lock's corner to whole
        // units can shorten its sides (0.4 mm along (3, 4) rounds to 0.36).
        for deg in (0..360).step_by(7) {
            let a = (deg as f64).to_radians();
            let d = two_runs(P::new(a.cos(), a.sin()));
            for lock in [
                Lock::default(),
                Lock::new(LockStyle::Triangle, 0.4, 3),
                Lock::new(LockStyle::Back, 0.2, 2),
            ] {
                let cmds = stream(&d, lock, 4.0);
                let shortest = stitch_lengths(&cmds)
                    .into_iter()
                    .fold(f64::INFINITY, f64::min);
                assert!(shortest >= 4.0, "{deg}° {lock:?}: a {shortest} stitch");
            }
        }
        // (Without a shortest stitch, that one is as it rounds.)
        let d = two_runs(P::new(0.6, 0.8));
        let cmds = stream(&d, Lock::default(), 0.0);
        assert!(stitch_lengths(&cmds).iter().any(|l| *l < 4.0));
    }

    #[test]
    fn stitches_rounded_too_short_are_merged_in_the_file() {
        // 0.44 mm apart, but 0.4 and then 0.3 once on whole units.
        let pts = vec![
            P::new(0.0, 0.0),
            P::new(30.0, 0.0),
            P::new(34.4, 0.0),
            P::new(37.6, 0.0),
            P::new(60.0, 0.0),
        ];
        let d = Design {
            blocks: vec![Block {
                color: [0, 0, 0],
                runs: vec![Run {
                    pts,
                    trim_before: false,
                }],
            }],
            ..Default::default()
        };
        let none = Lock::new(LockStyle::None, 0.4, 4);
        let xs = |cmds: &[Cmd]| -> Vec<f64> {
            cmds.iter()
                .filter(|c| c.op == Op::Stitch)
                .map(|c| c.x)
                .collect()
        };
        assert_eq!(xs(&stream(&d, none, 0.0)), [0.0, 30.0, 34.0, 38.0, 60.0]);
        assert_eq!(xs(&stream(&d, none, 4.0)), [0.0, 30.0, 34.0, 38.0, 60.0]);
        assert_eq!(xs(&stream(&d, none, 5.0)), [0.0, 30.0, 38.0, 60.0]);
    }
}

#[cfg(test)]
mod step_tests {
    use super::*;
    use crate::design::{Block, Run};

    /// A design whose one block sews `pts` as a single run.
    fn design(pts: Vec<P>) -> Design {
        Design {
            blocks: vec![Block {
                color: [0, 0, 0],
                runs: vec![Run {
                    pts,
                    trim_before: false,
                }],
            }],
            ..Default::default()
        }
    }

    /// The command stream with no locks and the DST step limit.
    fn steps(d: &Design) -> Vec<Cmd> {
        commands(
            d,
            &StreamOptions {
                lock: Lock::new(LockStyle::None, 0.4, 4),
                min_stitch: 0.0,
                max_step: 121.0,
            },
        )
    }

    #[test]
    fn vp3_counts_blocks_including_stops_in_one_byte() {
        let mut d = design(vec![P::default(), P::new(5.0, 2.0)]);
        d.blocks.resize(255, d.blocks[0].clone());
        let bytes = write_format(&d, "vp3").unwrap();
        let after_string = |i| i + 2 + usize::from(u16::from_be_bytes([bytes[i], bytes[i + 1]]));
        let header = after_string(after_string(6) + 7);
        assert_eq!(bytes[header + 21], 255);
        assert_eq!(read::read_stitch_file(&bytes, "vp3").unwrap().blocks.len(), 255);
        d.blocks.push(d.blocks[0].clone());
        assert!(write_format(&d, "VP3").unwrap_err().to_string().contains("256"));
        assert!(more::write_vp3(&d).is_err());
        assert!(write_format(&d, "pes").is_ok());
    }

    #[test]
    fn stops_cannot_wrap_the_pec_color_count() {
        let mut d = design(vec![P::default(), P::new(5.0, 2.0)]);
        d.blocks.resize(256, d.blocks[0].clone());
        for ext in ["pes", "pec"] {
            let bytes = write_format(&d, ext).unwrap();
            let back = read::read_stitch_file(&bytes, ext).unwrap();
            assert_eq!(back.blocks.len(), 256);
        }
        d.blocks.push(d.blocks[0].clone());
        for ext in ["PES", "pec"] {
            assert!(write_format(&d, ext).unwrap_err().to_string().contains("257"));
        }
        assert!(write_format(&d, "exp").is_ok());
    }

    #[test]
    fn fractional_limits_and_skipped_points_keep_their_owners() {
        let mut d = design(vec![
            P::new(f64::NAN, 0.0),
            P::new(-4.0, 1.0),
            P::new(f64::INFINITY, 0.0),
            P::new(5.0, -2.0),
        ]);
        d.stitch_shapes = vec![vec![vec![(0, 0), (1, 1), (3, 2)]]];
        let opt = StreamOptions {
            lock: Lock::new(LockStyle::None, 0.4, 4),
            min_stitch: 0.0,
            max_step: 2.9,
        };
        let (cmds, owners) = commands_owned(&d, &opt);
        assert_eq!(cmds, commands(&d, &opt));
        assert_eq!(cmds.len(), owners.len());
        assert!(cmds.windows(2).all(|w| (w[1].x - w[0].x).abs() <= 2.0
            && (w[1].y - w[0].y).abs() <= 2.0));
        assert_eq!(&owners[..3], &[Some(1); 3]);
        assert_eq!(&owners[3..9], &[Some(2); 6]);
        assert_eq!(owners[9], None);
    }

    /// Ordinary splitting is unchanged: a 500-unit move becomes five
    /// steps a format can hold.
    #[test]
    fn a_long_move_is_split_into_steps_the_format_can_hold() {
        let d = design(vec![P::new(0.0, 0.0), P::new(500.0, 0.0)]);
        let xs: Vec<f64> = steps(&d)
            .iter()
            .filter(|c| c.op == Op::Stitch)
            .map(|c| c.x)
            .collect();
        assert_eq!(xs, [0.0, 100.0, 200.0, 300.0, 400.0, 500.0]);
    }

    /// NaN and infinite points can't hang the splitter: they're skipped,
    /// not stitched to the origin, and everything written stays finite.
    #[test]
    fn a_file_opened_and_written_again_keeps_the_locks_it_has() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="80mm" height="40mm" viewBox="0 0 80 40">
<rect x="2" y="2" width="20" height="20" fill="#c00"/><rect x="50" y="2" width="20" height="20" fill="#c00"/>
<path id="run" d="M5 35H70" fill="none" stroke="#00c" stroke-width="0.3"/></svg>"##;
        for lock in [Lock::default(), Lock::new(LockStyle::Triangle, 0.6, 3), Lock::new(LockStyle::Back, 0.8, 2)] {
            let opt = StreamOptions { lock, min_stitch: 0.0, max_step: 121.0 };
            let sewn = |d: &Design| commands(d, &opt).iter().filter(|c| c.op == Op::Stitch).count();
            let mut d = crate::document::Document::from_svg(svg, "t", None).unwrap().plan();
            let first = sewn(&d);
            for _ in 0..3 {
                // (As a machine file reads back: runs between cuts, in blocks.)
                let mut blocks = vec![Block { color: [0; 3], runs: vec![] }];
                let mut run: Vec<P> = Vec::new();
                for c in commands(&d, &opt) {
                    if c.op == Op::Stitch {
                        run.push(P::new(c.x, c.y));
                    } else if !run.is_empty() {
                        let trim_before = !blocks[blocks.len() - 1].runs.is_empty();
                        blocks.last_mut().unwrap().runs.push(Run { pts: std::mem::take(&mut run), trim_before });
                    }
                    if c.op == Op::ColorChange {
                        blocks.push(Block { color: [blocks.len() as u8; 3], runs: vec![] });
                    }
                }
                d = Design { blocks, ..Default::default() };
                assert_eq!(sewn(&d), first, "{lock:?}");
            }
        }
        // A tiny loop that only comes back round is no lock.
        let at = |pts: &[(f64, f64)]| locked_already(pts.iter().map(|&(x, y)| P::new(x, y)), &Lock::default());
        assert!(!at(&[(0.0, 0.0), (3.0, 7.0), (4.0, 3.0), (0.0, 4.0), (1.0, 0.0), (6.0, 1.0)]));
        assert!(at(&[(0.0, 0.0), (4.0, 0.0), (0.0, 0.0), (4.0, 0.0), (0.0, 0.0), (30.0, 0.0)]));
        // Stitches with none are still given theirs.
        let bare = Design {
            blocks: vec![Block {
                color: [0; 3],
                runs: vec![Run { pts: (0..9).map(|k| P::new(k as f64 * 20.0, 0.0)).collect(), trim_before: false }],
            }],
            ..Default::default()
        };
        let opt = StreamOptions { lock: Lock::default(), min_stitch: 0.0, max_step: 121.0 };
        assert_eq!(commands(&bare, &opt).iter().filter(|c| c.op == Op::Stitch).count(), 9 + 8);
    }

    #[test]
    fn non_finite_points_are_skipped_not_drawn() {
        let d = design(vec![
            P::new(0.0, 0.0),
            P::new(f64::NAN, f64::NAN),
            P::new(50.0, 0.0),
            P::new(f64::INFINITY, 0.0),
            P::new(60.0, 0.0),
        ]);
        let cmds = steps(&d);
        assert!(
            cmds.iter().all(|c| c.x.is_finite() && c.y.is_finite()),
            "{cmds:?}"
        );
        // The pen goes 0 → 50 → 60; taken as the origin, the bad points
        // would have drawn a stitch back through (0, 0) on the way.
        let xs: Vec<f64> = cmds
            .iter()
            .filter(|c| c.op == Op::Stitch)
            .map(|c| c.x)
            .collect();
        assert_eq!(xs, [0.0, 50.0, 60.0]);
    }

    /// A run with nothing finite in it stitches nothing at all.
    #[test]
    fn a_run_of_only_non_finite_points_is_skipped() {
        let d = design(vec![P::new(f64::NAN, 0.0), P::new(0.0, f64::INFINITY)]);
        assert!(steps(&d).is_empty());
    }

    /// Coordinates too large to count steps for are clamped instead of
    /// exhausting memory: the move still splits, within the limit.
    #[test]
    fn absurd_coordinates_are_clamped_not_multiplied() {
        let d = design(vec![
            P::new(0.0, 0.0),
            P::new(1e300, -1e300),
            P::new(10.0, 0.0),
        ]);
        let cmds = steps(&d);
        assert!(cmds.len() < 1_000_000, "{} commands", cmds.len());
        assert!(
            cmds.windows(2)
                .all(|w| { (w[1].x - w[0].x).abs() <= 121.0 && (w[1].y - w[0].y).abs() <= 121.0 }),
            "every step fits the format"
        );
    }

    /// A move with a step limit below one grid unit is dropped without
    /// the stream claiming to have reached it.
    #[test]
    fn an_unsplittable_move_is_dropped_not_drawn() {
        // Even one unit cannot be split into sub-unit steps.
        let d = design(vec![P::new(0.0, 0.0), P::new(1.0, 0.0)]);
        let cmds = commands(
            &d,
            &StreamOptions {
                lock: Lock::new(LockStyle::None, 0.4, 4),
                min_stitch: 0.0,
                max_step: 0.001,
            },
        );
        assert!(cmds.iter().all(|c| c.x == 0.0), "{cmds:?}");
    }
}

#[cfg(test)]
mod ciede2000_tests {
    use super::*;

    #[test]
    fn reference_pairs() {
        // Sharma, Wu & Dalal (2005) test data, pairs 1 and 7.
        let d = delta_e2000([50.0, 2.6772, -79.7751], [50.0, 0.0, -82.7485]);
        assert!((d - 2.0425).abs() < 1e-3, "{d}");
        let d = delta_e2000([50.0, 0.0, 0.0], [50.0, -1.0, 2.0]);
        assert!((d - 2.3669).abs() < 1e-3, "{d}");
    }

    #[test]
    fn a_saturated_blue_matches_a_blue_thread() {
        let pal: Vec<[u8; 3]> = pec_data::PEC_PALETTE
            .iter()
            .skip(1)
            .map(|&(r, g, b, _)| [r, g, b])
            .collect();
        let best = pal
            .iter()
            .min_by(|x, y| {
                perceptual_distance([20, 64, 200], **x)
                    .total_cmp(&perceptual_distance([20, 64, 200], **y))
            })
            .unwrap();
        assert_eq!(*best, [11, 61, 145], "Ultramarine, not Purple");
    }
}

#[cfg(test)]
mod mac_document_types {
    use super::READABLE_FORMATS;

    /// The Finder offers ZigZag in Open With only for the types its
    /// Info.plist names: every format ZigZag reads is there.
    #[test]
    fn the_mac_app_names_every_format_it_reads() {
        let plist = include_str!("../../packaging/macos/Info.plist");
        for ext in READABLE_FORMATS {
            assert!(
                plist.contains(&format!("<string>dev.zigzag.{ext}</string>"))
                    && plist.contains(&format!("<string>{ext}</string>")),
                "Info.plist doesn't declare .{ext}"
            );
        }
        assert!(plist.contains("<string>public.svg-image</string>"));
    }
}

//! Reading machine files (PES, PEC, DST, EXP, JEF, VP3, ZHS, and Coloreel's CSE:
//! see [`super::cse`]) into stitch blocks, and turning them into an editable
//! SVG of manual-stitch paths.
//! Decoding follows pyembroidery (MIT License, Copyright (c) 2018 Tatarize).

mod inf;
mod zhs;

pub use inf::exp_companion;

use super::jef_data::JEF_PALETTE;
use super::pec_data::PEC_PALETTE;
use crate::geom::{P, Polyline};
use crate::params::AppliqueStep;
use anyhow::{Result, bail};
use std::fmt::Write;

/// One thread color's worth of stitching: runs separated by jumps/trims.
#[derive(Clone, Debug, Default)]
pub struct StitchBlock {
    pub color: [u8; 3],
    pub runs: Vec<Polyline>,
    /// For each run: whether the thread was cut before it (the file said
    /// trim, or, as DST and JEF say it, three or more jumps in a row).
    pub trims: Vec<bool>,
    /// Whether the file or its companion gave this color.
    pub given: bool,
    /// The thread as the file names it, where it does (PES from version 5,
    /// VP3, ZHS, EXP with an INF).
    pub thread: Option<FileThread>,
    pub vp3: Option<Vp3Thread>,
    /// The appliqué step the file says this is (PES, PEC).
    pub step: Option<AppliqueStep>,
}

/// A thread as a machine file names it: its maker (and line), number and
/// name, any of which may be empty.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileThread {
    pub brand: String,
    pub number: String,
    pub name: String,
}

impl FileThread {
    /// The maker and its line as one, without saying the line twice
    /// ("Madeira" + "Madeira Rayon").
    fn new(brand: &str, line: &str, number: &str, name: &str) -> Option<FileThread> {
        // (A text field's padding can follow its NUL: the text ends there.
        // No control character is kept: they aren't thread names, and an
        // attribute holding one can't be read back.)
        let clean = |s: &str| {
            let s = s.trim_start_matches(|c: char| c == '\0' || c.is_whitespace());
            let s = s.split('\0').next().unwrap_or("");
            s.chars().filter(|c| !c.is_control()).collect::<String>().trim().to_string()
        };
        let (brand, line) = (clean(brand), clean(line));
        let brand = if line.is_empty() || brand.to_lowercase().contains(&line.to_lowercase()) {
            brand
        } else if brand.is_empty() || line.to_lowercase().contains(&brand.to_lowercase()) {
            line
        } else {
            format!("{brand} {line}")
        };
        // (Some writers put the color itself where the name goes: "#cc2222",
        // "R255 G197 B0". That's no name.)
        let name = clean(name);
        let is_color = |n: &str| {
            let hex = n.strip_prefix('#').unwrap_or(n);
            (hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()) && n.starts_with('#'))
                || n.split_whitespace().count() == 3
                    && n.split_whitespace().zip(["R", "G", "B"]).all(|(w, k)| {
                        w.strip_prefix(k).is_some_and(|v| v.parse::<u8>().is_ok())
                    })
        };
        let t = FileThread {
            brand,
            number: clean(number),
            name: if is_color(&name) { String::new() } else { name },
        };
        (t != FileThread::default()).then_some(t)
    }
}

/// On an object opened from a machine file: the thread the file gave it,
/// as `#rrggbb;maker;number;name` (the last three may be empty), or `none`
/// where the file gave no color (DST, EXP). Kept as the object is
/// recolored, so the file's own colors can be named and put back.
pub const THREAD_ATTR: &str = "data-zigzag-thread";

/// A VP3 thread's shades, type and weight, and its optional catalogue
/// identity. Different catalogue numbers may use the same RGB and codes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Vp3Thread {
    numeric: Vec<u8>,
    pub(crate) label: Option<FileThread>,
}

pub const VP3_ATTR: &str = "data-zigzag-vp3";

/// On an object opened from a PES or PEC: the appliqué step the file said
/// it is ([`AppliqueStep::parse_mark`]), so it's said again on export. Like
/// a VP3 thread, it holds only while the object keeps the file's color.
pub const APPLIQUE_ATTR: &str = "data-zigzag-applique";

/// What a file said of an object's thread: kept with it wherever it goes.
pub const THREAD_ATTRS: [&str; 3] = [THREAD_ATTR, VP3_ATTR, APPLIQUE_ATTR];

impl Vp3Thread {
    pub(super) fn new(bytes: &[u8]) -> Option<Self> {
        let count = usize::from(*bytes.first()?);
        (count > 0 && bytes.len() == 4 + count * 6).then(|| Self {
            numeric: bytes.to_vec(),
            label: None,
        })
    }

    pub fn parse(value: &str) -> Option<Self> {
        use base64::Engine;
        // At most 255 shades, even on an untrusted SVG.
        if value.len() > 2048 {
            return None;
        }
        Self::new(&base64::engine::general_purpose::STANDARD.decode(value).ok()?)
    }

    pub fn color(&self) -> [u8; 3] {
        [self.numeric[2], self.numeric[3], self.numeric[4]]
    }

    pub(crate) fn bytes(&self) -> &[u8] {
        &self.numeric
    }
}

/// An object's thread as the file gave it (see [`THREAD_ATTR`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OriginalThread {
    /// `None`: the file gave no color.
    pub color: Option<[u8; 3]>,
    pub thread: Option<FileThread>,
    pub vp3: Option<Vp3Thread>,
    pub step: Option<AppliqueStep>,
}

impl OriginalThread {
    pub fn parse(v: &str) -> Option<OriginalThread> {
        let v = v.trim();
        if v == "none" {
            return Some(OriginalThread::default());
        }
        let mut f = v.splitn(4, ';');
        let color = crate::params::parse_hex(f.next()?)?;
        let (brand, number, name) = (
            f.next().unwrap_or(""),
            f.next().unwrap_or(""),
            f.next().unwrap_or(""),
        );
        let thread = FileThread {
            brand: brand.into(),
            number: number.into(),
            name: name.into(),
        };
        Some(OriginalThread {
            color: Some(color),
            vp3: None,
            step: None,
            thread: (thread != FileThread::default()).then_some(thread),
        })
    }
    pub fn format(&self) -> String {
        let Some([r, g, b]) = self.color else {
            return "none".into();
        };
        let mut s = format!("#{r:02x}{g:02x}{b:02x}");
        if let Some(t) = &self.thread {
            // (No field may hold the separator but the last.)
            let field = |v: &str| v.replace(';', ",");
            s.push_str(&format!(";{};{};{}", field(&t.brand), field(&t.number), t.name));
        }
        s
    }
}

impl StitchBlock {
    fn thread_attributes(&self) -> String {
        use base64::Engine;
        let mut attrs = format!(r#" {THREAD_ATTR}="{}""#, attr_escape(&self.original().format()));
        if let Some(t) = &self.vp3 {
            let data = base64::engine::general_purpose::STANDARD.encode(t.bytes());
            let _ = write!(attrs, r#" {VP3_ATTR}="{data}""#);
        }
        if let Some(step) = self.step {
            let _ = write!(attrs, r#" {APPLIQUE_ATTR}="{}""#, step.name());
        }
        attrs
    }

    /// The thread this block was given, as kept on its objects.
    pub fn original(&self) -> OriginalThread {
        OriginalThread {
            color: self.given.then_some(self.color),
            thread: self.thread.clone(),
            vp3: self.vp3.clone(),
            step: self.step,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct StitchFile {
    pub name: String,
    pub blocks: Vec<StitchBlock>,
    /// What's wrong with the file itself, in plain words (cut short, codes
    /// it doesn't know, a header that disagrees with the stitches).
    pub notes: Vec<String>,
    /// Stitches are missing, or may be: the file was cut short, or has a
    /// code that isn't known. (Its other notes leave the stitches whole.)
    pub incomplete: bool,
    /// Read from a machine file (not made here): its objects keep the
    /// threads it gave them ([`THREAD_ATTR`]).
    pub opened: bool,
}

impl StitchFile {
    /// A VP3 with nothing to sew isn't opened. (One that's damaged or cut
    /// short is, as far as it goes: see `Document::incomplete`.)
    pub(crate) fn check_vp3_import(&self, ext: &str) -> Result<()> {
        if ext.eq_ignore_ascii_case("vp3") && self.blocks.is_empty() {
            bail!("the VP3 file has no stitches in it");
        }
        Ok(())
    }
}

/// Jumps in a row a machine takes as a trim, in formats with no trim of
/// their own (DST, JEF): the usual setting.
pub const JUMPS_FOR_TRIM: usize = 3;

/// Builder that tracks position and splits runs/blocks.
struct Builder {
    blocks: Vec<StitchBlock>,
    pos: P,
    jumped: bool,
    /// Since the last stitch: a trim, and how many jumps.
    trim: bool,
    jumps: usize,
    /// The file's end mark was read.
    ended: bool,
    notes: Vec<String>,
    /// See [`StitchFile::incomplete`].
    incomplete: bool,
    /// Each block's thread as the file names it, by block.
    threads: Vec<Option<FileThread>>,
    /// Each block's appliqué step, where the file says it's one.
    steps: Vec<Option<AppliqueStep>>,
}

impl Builder {
    fn new() -> Self {
        Builder {
            blocks: vec![StitchBlock::default()],
            pos: P::default(),
            jumped: true,
            trim: false,
            jumps: 0,
            ended: false,
            notes: Vec::new(),
            incomplete: false,
            threads: Vec::new(),
            steps: Vec::new(),
        }
    }
    fn stitch(&mut self, dx: f64, dy: f64) {
        let from = self.pos;
        self.pos = self.pos + P::new(dx, dy);
        let blk = self.blocks.last_mut().unwrap();
        if self.jumped || blk.runs.is_empty() {
            blk.runs.push(vec![from]);
            blk.trims.push(self.trim || self.jumps >= JUMPS_FOR_TRIM);
            self.jumped = false;
        }
        self.trim = false;
        self.jumps = 0;
        blk.runs.last_mut().unwrap().push(self.pos);
    }
    fn jump(&mut self, dx: f64, dy: f64) {
        self.pos = self.pos + P::new(dx, dy);
        self.jumped = true;
        self.jumps += 1;
    }
    /// The thread is cut here (the move, if any, comes as a jump).
    fn cut(&mut self) {
        self.jumped = true;
        self.trim = true;
    }
    fn color_change(&mut self) {
        self.blocks.push(StitchBlock::default());
        self.jumped = true;
        self.trim = false;
        self.jumps = 0;
    }
    /// The thread's color changes here with nothing else happening (no
    /// stop, no cut): what follows goes in a block of its own, carrying on
    /// from this point.
    fn split(&mut self) {
        self.blocks.push(StitchBlock::default());
        self.jumped = true;
    }
    /// A note on the file itself (said once).
    fn note(&mut self, what: impl Into<String>) {
        let what = what.into();
        if !self.notes.contains(&what) {
            self.notes.push(what);
        }
    }
    /// A note that stitches are missing.
    fn cut_short(&mut self, what: impl Into<String>) {
        self.incomplete = true;
        self.note(what);
    }
    /// The blocks, the notes and whether it's incomplete (with a note for a missing end mark, unless
    /// `needs_end` is false: a format without one).
    fn finish(
        mut self,
        colors: impl IntoIterator<Item = Option<[u8; 3]>>,
        needs_end: bool,
    ) -> (Vec<StitchBlock>, Vec<String>, bool) {
        if needs_end && !self.ended {
            self.cut_short("It ends without the mark that closes a design: the file may have been cut short, so the end of the design may be missing.");
        }
        let mut colors = colors.into_iter();
        for (i, b) in self.blocks.iter_mut().enumerate() {
            if let Some(Some(color)) = colors.next() {
                b.color = color;
                b.given = true;
            }
            b.thread = self.threads.get(i).cloned().flatten();
            b.step = self.steps.get(i).copied().flatten();
            // Drop the single-point runs left by jumps (a cut before one
            // goes to the run after it).
            let mut runs = Vec::with_capacity(b.runs.len());
            let mut trims = Vec::with_capacity(b.runs.len());
            let mut carry = false;
            for (r, t) in b.runs.drain(..).zip(b.trims.drain(..)) {
                if r.len() >= 2 {
                    runs.push(r);
                    trims.push(t || carry);
                    carry = false;
                } else {
                    carry |= t;
                }
            }
            b.runs = runs;
            b.trims = trims;
        }
        self.blocks.retain(|b| !b.runs.is_empty());
        assign_stand_ins(&mut self.blocks);
        (self.blocks, self.notes, self.incomplete)
    }
}

/// The first eight stand-ins, as in older designs.
const DEFAULT_COLORS: [[u8; 3]; 8] = [
    [30, 30, 30],
    [200, 40, 40],
    [30, 90, 170],
    [240, 180, 30],
    [40, 140, 70],
    [130, 60, 150],
    [230, 120, 30],
    [90, 90, 90],
];

/// Equal RGBs can be grouped into one pass by the planner. Give every
/// unknown thread its own color, avoiding any supplied by a partial chart.
fn assign_stand_ins(blocks: &mut [StitchBlock]) {
    if blocks.iter().all(|b| b.given) {
        return;
    }
    let given: std::collections::HashSet<_> =
        blocks.iter().filter(|b| b.given).map(|b| b.color).collect();
    // An odd step through 24-bit RGB visits every color once. The golden
    // ratio step spreads consecutive choices across the color space.
    let more = (1..=0x1000000u32)
        .map(|i| {
            let [_, r, g, b] = i.wrapping_mul(0x9e3779).to_be_bytes();
            [r, g, b]
        })
        .filter(|c| !DEFAULT_COLORS.contains(c));
    let mut colors = DEFAULT_COLORS.into_iter().chain(more).filter(|c| !given.contains(c));
    for block in blocks.iter_mut().filter(|b| !b.given) {
        block.color = colors.next().unwrap_or_default();
    }
}

fn signed7(b: u8) -> i32 {
    if b > 63 { b as i32 - 128 } else { b as i32 }
}

fn signed12(v: u16) -> i32 {
    let v = (v & 0xFFF) as i32;
    if v > 0x7FF { v - 0x1000 } else { v }
}

/// Does the PEC stitch data at `i` start with the design box offset
/// (`0x9000 | -left`, `0x9000 | -top`)? Brother's own files always have it.
/// PES files ZigZag wrote before it was added go straight into the
/// stitches, and their first record (a jump) has the same form, so check
/// the geometry: with the offset, the stitches that follow reach exactly to
/// the box's top-left corner.
fn has_box_offset(d: &[u8], i: usize) -> bool {
    let Some(w) = d.get(i..i + 4) else {
        return false;
    };
    if w[0] & 0x80 == 0 || w[2] & 0x80 == 0 {
        return false;
    }
    let left = -i64::from(signed12(u16::from_be_bytes([w[0], w[1]])));
    let top = -i64::from(signed12(u16::from_be_bytes([w[2], w[3]])));
    let (mut x, mut y) = (0i64, 0i64);
    let (mut min_x, mut min_y) = (i64::MAX, i64::MAX);
    let mut k = i + 4;
    while let Some(&v1) = d.get(k) {
        if v1 == 0xFF {
            break;
        }
        if v1 == 0xFE && d.get(k + 1) == Some(&0xB0) {
            k += 3;
            continue;
        }
        let mut delta = [0i32; 2];
        for v in &mut delta {
            let Some(&b) = d.get(k) else { return false };
            if b & 0x80 != 0 {
                let Some(&b2) = d.get(k + 1) else {
                    return false;
                };
                *v = signed12(u16::from_be_bytes([b, b2]));
                k += 2;
            } else {
                *v = signed7(b);
                k += 1;
            }
        }
        x = x.saturating_add(i64::from(delta[0]));
        y = y.saturating_add(i64::from(delta[1]));
        min_x = min_x.min(x);
        min_y = min_y.min(y);
    }
    // A unit or two of slack for writers that round the box differently.
    min_x != i64::MAX && min_x.abs_diff(left) <= 2 && min_y.abs_diff(top) <= 2
}

fn i32le(d: &[u8], at: usize) -> Option<i32> {
    Some(i32::from_le_bytes(d.get(at..at + 4)?.try_into().ok()?))
}

/// Decode a PEC block starting at `start` (just after any "#PEC0001").
/// The threads a PES file lists in its header (from version 5): each one's
/// color and, where it says, its maker, number and name. Empty for older
/// versions and for headers with fills, motifs or feathers it can't step
/// over. (The layouts are pyembroidery's, MIT License, Copyright (c) 2018
/// Tatarize.)
fn pes_threads(d: &[u8]) -> Vec<([u8; 3], Option<FileThread>)> {
    // What comes before the thread list, by version: bytes to step over,
    // and where a string (a hoop's or an image's name) sits between them.
    let steps: &[usize] = match d.get(4..8) {
        Some(b"0050" | b"0055" | b"0056") => &[24, 24],
        Some(b"0060" | b"0070") => &[36, 24],
        Some(b"0080") => &[38, 26],
        Some(b"0090") => &[14, 30, 34],
        Some(b"0100") => &[14, 38, 34],
        _ => return Vec::new(),
    };
    // (After the magic, the PEC block's offset and four bytes.)
    let at = 12 + 4;
    let string = |at: &mut usize| -> Option<String> {
        let n = *d.get(*at)? as usize;
        let s = d.get(*at + 1..*at + 1 + n)?;
        *at += 1 + n;
        Some(String::from_utf8_lossy(s).into_owned())
    };
    let u16le = |at: &mut usize| -> Option<usize> {
        let b = d.get(*at..*at + 2)?;
        *at += 2;
        Some(u16::from_le_bytes([b[0], b[1]]) as usize)
    };
    let read = || -> Option<Vec<([u8; 3], Option<FileThread>)>> {
        let mut at = at;
        for _ in 0..5 {
            string(&mut at)?; // name, category, author, keywords, comments
        }
        for (k, &n) in steps.iter().enumerate() {
            at += n;
            if k + 1 < steps.len() {
                string(&mut at)?;
            }
        }
        // Programmable fills, motifs, feather patterns: each would have to
        // be read to get past it.
        for _ in 0..3 {
            if u16le(&mut at)? != 0 {
                return None;
            }
        }
        let count = u16le(&mut at)?;
        let mut threads = Vec::with_capacity(count.min(256));
        for _ in 0..count {
            let number = string(&mut at)?;
            let c = d.get(at..at + 3)?;
            let color = [c[0], c[1], c[2]];
            at += 3 + 5;
            let name = string(&mut at)?;
            let brand = string(&mut at)?;
            let line = string(&mut at)?;
            threads.push((color, FileThread::new(&brand, &line, &number, &name)));
        }
        Some(threads)
    };
    read().unwrap_or_default()
}

fn read_pec(d: &[u8], start: usize) -> Result<StitchFile> {
    read_pec_with(d, start, Vec::new())
}

/// A PEC block, its threads as the PES header lists them (`table`; empty:
/// the PEC's own palette colors).
fn read_pec_with(
    d: &[u8],
    start: usize,
    mut table: Vec<([u8; 3], Option<FileThread>)>,
) -> Result<StitchFile> {
    let label_at = start + 3;
    let name = String::from_utf8_lossy(d.get(label_at..label_at + 16).unwrap_or_default())
        .trim()
        .to_string();
    let cc_at = label_at + 16 + 0xF + 2 + 0xC;
    let Some(&cc) = d.get(cc_at) else {
        bail!("PEC header is truncated")
    };
    let ncolors = cc as usize + 1;
    let indices: Vec<usize> = (0..ncolors)
        .map(|i| d.get(cc_at + 1 + i).copied().unwrap_or(0) as usize % PEC_PALETTE.len())
        .collect();
    // The PES header's threads, where it lists them: one for each thread
    // change, or (fewer) one for each PEC color, in the order the colors
    // first come. Else the PEC palette's.
    let threads: Vec<([u8; 3], Option<FileThread>)> = if table.len() >= ncolors {
        table.truncate(ncolors);
        table
    } else if !table.is_empty() {
        let mut table = table.into_iter();
        let mut by_index: Vec<(usize, ([u8; 3], Option<FileThread>))> = Vec::new();
        indices
            .iter()
            .map(|&idx| {
                if let Some((_, t)) = by_index.iter().find(|(k, _)| *k == idx) {
                    return t.clone();
                }
                let (r, g, b, _) = PEC_PALETTE[idx];
                let t = table.next().unwrap_or(([r, g, b], None));
                by_index.push((idx, t.clone()));
                t
            })
            .collect()
    } else {
        indices
            .iter()
            .map(|&idx| {
                let (r, g, b, _) = PEC_PALETTE[idx];
                ([r, g, b], None)
            })
            .collect()
    };
    let palette: Vec<[u8; 3]> = threads.iter().map(|t| t.0).collect();
    let mut i = cc_at + 1 + ncolors + (0x1D0 - cc as usize);
    i += 3; // stitch block length (u24)
    i += 0x0B;
    if has_box_offset(d, i) {
        i += 4;
    }
    let mut bld = Builder::new();
    while let Some(&v1) = d.get(i) {
        if v1 == 0xFF {
            bld.ended = true;
            break;
        }
        let Some(&v2) = d.get(i + 1) else {
            break;
        };
        if v1 == 0xFE && v2 == 0xB0 {
            i += 3;
            bld.color_change();
            continue;
        }
        let (mut jump, mut trim) = (false, false);
        let x;
        let mut v2 = v2;
        if v1 & 0x80 != 0 {
            trim |= v1 & 0x20 != 0;
            jump |= v1 & 0x10 != 0;
            x = signed12(((v1 as u16) << 8) | v2 as u16);
            i += 2;
            let Some(&n) = d.get(i) else { break };
            v2 = n;
        } else {
            x = signed7(v1);
            i += 1;
        }
        let y;
        if v2 & 0x80 != 0 {
            trim |= v2 & 0x20 != 0;
            jump |= v2 & 0x10 != 0;
            let Some(&v3) = d.get(i + 1) else { break };
            y = signed12(((v2 as u16) << 8) | v3 as u16);
            i += 2;
        } else {
            y = signed7(v2);
            i += 1;
        }
        if trim {
            bld.cut();
        }
        if jump || trim {
            bld.jump(x as f64, y as f64);
        } else {
            bld.stitch(x as f64, y as f64);
        }
    }
    // (A thread change with nothing sewn after it, just before the end, is
    // a stop, not another thread.)
    let stop_at_end = bld.blocks.len() > 1 && bld.blocks.last().is_some_and(|b| b.runs.is_empty());
    let changes = bld.blocks.len() - usize::from(stop_at_end);
    if changes != ncolors {
        bld.note(format!(
            "Its header lists {ncolors} thread{} but the stitches change thread {} time{}: a machine may show the wrong colours.",
            if ncolors == 1 { "" } else { "s" },
            changes.saturating_sub(1),
            if changes == 2 { "" } else { "s" }
        ));
    }
    bld.threads = threads.into_iter().map(|t| t.1).collect();
    bld.steps = (0..ncolors).map(|i| super::pes::applique_step(*d.get(cc_at + 1 + i)?)).collect();
    let (blocks, notes, incomplete) = bld.finish(palette.into_iter().map(Some), true);
    Ok(StitchFile {
        name,
        blocks,
        notes,
        incomplete,
        opened: false,
    })
}

fn read_dst(d: &[u8]) -> Result<StitchFile> {
    read_dst_colored(d, &mut |_| None)
}

/// Where a stitch is in a DST, for whoever colors it.
#[derive(Clone, Copy, Debug)]
pub(super) struct DstStitch {
    /// Which thread: 0, and one more after each color change.
    pub thread: usize,
    /// The stitch's record in the file, counting every record from 0
    /// (stitches, jumps and color changes alike).
    pub record: usize,
    /// The same, counted from the thread's first record.
    pub in_thread: usize,
}

/// A DST whose colors come from outside it: `color_of` says each stitch's
/// color (`None`: the file's own, or a stand-in). Where the color changes
/// along a thread, the thread is split into a block per color.
pub(super) fn read_dst_colored(
    d: &[u8],
    color_of: &mut dyn FnMut(DstStitch) -> Option<[u8; 3]>,
) -> Result<StitchFile> {
    if d.len() < 512 {
        bail!("DST file is too short");
    }
    let header = String::from_utf8_lossy(&d[..512]);
    let mut name = String::new();
    let mut colors = Vec::new();
    for line in header.split(['\r', '\n']) {
        if let Some(v) = line.strip_prefix("LA:") {
            name = v.trim().to_string();
        }
        if let Some(v) = line.strip_prefix("TC:")
            && let Some(c) = crate::params::parse_hex(v.split(',').next().unwrap_or("").trim())
        {
            colors.push(c);
        }
    }
    let bit = |b: u8, p: u8| ((b >> p) & 1) as i32;
    let mut bld = Builder::new();
    // Each block's color as given from outside, and which thread it's of.
    let mut given: Vec<Option<[u8; 3]>> = vec![None];
    let mut thread_of = vec![0usize];
    let (mut thread, mut thread_start) = (0usize, 0usize);
    for (record, r) in d[512..].chunks_exact(3).enumerate() {
        let (b0, b1, b2) = (r[0], r[1], r[2]);
        let dx = bit(b2, 2) * 81 - bit(b2, 3) * 81 + bit(b1, 2) * 27 - bit(b1, 3) * 27
            + bit(b0, 2) * 9
            - bit(b0, 3) * 9
            + bit(b1, 0) * 3
            - bit(b1, 1) * 3
            + bit(b0, 0)
            - bit(b0, 1);
        let dy = -(bit(b2, 5) * 81 - bit(b2, 4) * 81 + bit(b1, 5) * 27 - bit(b1, 4) * 27
            + bit(b0, 5) * 9
            - bit(b0, 4) * 9
            + bit(b1, 7) * 3
            - bit(b1, 6) * 3
            + bit(b0, 7)
            - bit(b0, 6));
        if b2 & 0b1111_0011 == 0b1111_0011 {
            bld.ended = true;
            break;
        } else if b2 & 0b1100_0011 == 0b1100_0011 {
            bld.color_change();
            bld.jump(dx as f64, dy as f64);
            thread += 1;
            thread_start = record + 1;
            given.push(None);
            thread_of.push(thread);
        } else if b2 & 0b1000_0011 == 0b1000_0011 {
            bld.jump(dx as f64, dy as f64);
        } else {
            let at = DstStitch {
                thread,
                record,
                in_thread: record - thread_start,
            };
            if let Some(c) = color_of(at) {
                let last = given.last_mut().unwrap();
                match *last {
                    None => *last = Some(c),
                    Some(was) if was != c => {
                        bld.split();
                        given.push(Some(c));
                        thread_of.push(thread);
                    }
                    Some(_) => {}
                }
            }
            bld.stitch(dx as f64, dy as f64);
        }
    }
    // A color given from outside, else the header's for that thread, else
    // a stand-in.
    let colors = given
        .into_iter()
        .zip(thread_of)
        .map(|(c, t)| c.or_else(|| colors.get(t).copied()));
    let (blocks, notes, incomplete) = bld.finish(colors, true);
    Ok(StitchFile {
        name,
        blocks,
        notes,
        incomplete,
        opened: false,
    })
}

/// EXP and JEF share the stitch encoding; `jump_code` differs (EXP 0x04, JEF 0x02).
fn read_exp_like(d: &[u8], jump_code: u8, colors: &[[u8; 3]]) -> (Vec<StitchBlock>, Vec<String>, bool) {
    let s8 = |b: u8| b as i8 as f64;
    let mut bld = Builder::new();
    let mut i = 0;
    const PARTIAL: &str = "It ends in the middle of a stitch record: the file was cut short.";
    while i < d.len() {
        if i + 1 >= d.len() {
            bld.cut_short(PARTIAL);
            break;
        }
        let (b0, b1) = (d[i], d[i + 1]);
        i += 2;
        if b0 != 0x80 {
            bld.stitch(s8(b0), -s8(b1));
            continue;
        }
        let ctrl = b1;
        if ctrl == 0x10 {
            bld.ended = true;
            break;
        }
        if i + 1 >= d.len() {
            bld.cut_short(PARTIAL);
            break;
        }
        let (x, y) = (s8(d[i]), -s8(d[i + 1]));
        i += 2;
        match ctrl {
            // A trim (EXP's, and some JEF writers').
            0x80 => bld.cut(),
            0x01 => {
                bld.color_change();
                if x != 0.0 || y != 0.0 {
                    bld.jump(x, y);
                }
            }
            0x02 if jump_code == 0x02 => bld.jump(x, y),
            0x02 => bld.stitch(x, y),
            0x04 => bld.jump(x, y),
            other => {
                bld.cut_short(format!(
                    "It has a code ZigZag doesn't know (0x{other:02X}, {} bytes in): what follows it was left out.",
                    i - 4
                ));
                break;
            }
        }
    }
    // (EXP has no end mark: it just ends.)
    bld.finish(colors.iter().copied().map(Some), jump_code == 0x02)
}

fn read_jef(d: &[u8]) -> Result<StitchFile> {
    let Some(offset) = i32le(d, 0) else {
        bail!("JEF file is too short")
    };
    let Ok(offset) = usize::try_from(offset) else {
        bail!("JEF header points before the start of the file")
    };
    let ncolors = i32le(d, 24).unwrap_or(0).max(0) as usize;
    let colors: Vec<[u8; 3]> = (0..ncolors.min(256))
        .filter_map(|k| i32le(d, 116 + k * 4))
        .map(|idx| {
            let (r, g, b, _, _) = JEF_PALETTE[idx.unsigned_abs() as usize % JEF_PALETTE.len()];
            [r, g, b]
        })
        .collect();
    let body = d.get(offset..).unwrap_or_default();
    let (blocks, notes, incomplete) = read_exp_like(body, 0x02, &colors);
    Ok(StitchFile {
        name: String::new(),
        blocks,
        notes,
        incomplete,
        opened: false,
    })
}

/// A cursor over a VP3 file: big-endian fields, every read checked.
struct Vp3<'a> {
    d: &'a [u8],
    at: usize,
}

impl<'a> Vp3<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let end = self.at.checked_add(n).filter(|&e| e <= self.d.len());
        let Some(end) = end else {
            bail!("VP3 file is truncated")
        };
        let s = &self.d[self.at..end];
        self.at = end;
        Ok(s)
    }
    fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<usize> {
        let b = self.take(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]) as usize)
    }
    fn i32(&mut self) -> Result<i32> {
        let b = self.take(4)?;
        Ok(i32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }
    /// A length-prefixed string (16-bit byte count), skipped.
    fn skip_string(&mut self) -> Result<()> {
        self.string().map(|_| ())
    }
    /// A length-prefixed string (16-bit byte count).
    fn string(&mut self) -> Result<String> {
        let n = self.u16()?;
        Ok(String::from_utf8_lossy(self.take(n)?).into_owned())
    }
    /// A position field: thousandths of a millimetre, as 0.1 mm units.
    fn units(&mut self) -> Result<f64> {
        Ok(self.i32()? as f64 / 100.0)
    }

    /// Each nested record has its own length. Confine reads to that
    /// record even when enough bytes remain in the enclosing file.
    fn block(&mut self, kind: u8, short: &mut bool) -> Result<Self> {
        if self.take(3)? != [0, kind, 0] {
            bail!("unexpected VP3 block");
        }
        let length = usize::try_from(self.i32()?).map_err(|_| anyhow::anyhow!("invalid VP3 block length"))?;
        let left = self.d.len() - self.at;
        *short |= length > left;
        Ok(Self { d: self.take(length.min(left))?, at: 0 })
    }

    fn read_design(&mut self, file: &mut StitchFile) -> Result<()> {
        let center = P::new(self.units()?, -self.units()?);
        self.take(27)?; // design box and size
        self.skip_string()?;
        self.take(24)?; // scale, matrix and "xxPP"
        self.skip_string()?;
        let count = self.u16()?;
        for _ in 0..count {
            let mut color = self.block(5, &mut file.incomplete)?;
            let mut pos = center + P::new(color.units()?, -color.units()?);
            let at = color.at;
            let shades = color.u8()?;
            color.take(3 + 6 * usize::from(shades))?;
            let Some(mut thread) = Vp3Thread::new(&color.d[at..color.at]) else {
                bail!("VP3 thread has no shades")
            };
            let number = color.string()?;
            let name = color.string()?;
            let brand = color.string()?;
            thread.label = FileThread::new(&brand, "", &number, &name);
            let mut block = StitchBlock {
                color: thread.color(),
                given: true,
                thread: thread.label.clone(),
                vp3: Some(thread),
                ..Default::default()
            };
            color.take(8)?; // displacement to the end of the block
            let mut stitches = color.block(1, &mut file.incomplete)?;
            stitches.take(3)?; // 0A F6 00
            // A color block normally has a trailing zero outside the
            // stitch data. Never turn a trailer into a needle movement.
            if color.d[color.at..].iter().any(|&b| b != 0) {
                file.incomplete = true;
            }
            let mut trim = false;
            while stitches.at < stitches.d.len() {
                let Ok(pair) = stitches.take(2) else {
                    file.incomplete = true;
                    break;
                };
                let delta = match pair {
                    [0x80, 0x01] => {
                        let Ok(w) = stitches.take(4) else {
                            file.incomplete = true;
                            break;
                        };
                        let signed = |a, b| i16::from_be_bytes([a, b]) as f64;
                        P::new(signed(w[0], w[1]), signed(w[2], w[3]))
                    }
                    [0x80, 0x02] => continue, // end of long move
                    [0x80, 0x03] => {
                        trim = true;
                        continue;
                    }
                    // (A code that isn't known: what's after it is read.)
                    [0x80, _] => {
                        file.incomplete = true;
                        continue;
                    }
                    _ => P::new(pair[0] as i8 as f64, pair[1] as i8 as f64),
                };
                // The origin, thread start and position before a trim
                // are references for deltas, not additional needle points.
                // A move too long to sew also starts a new piece.
                pos = pos + delta;
                if block.runs.is_empty() || trim || delta.x.abs() > 255. || delta.y.abs() > 255. {
                    block.runs.push(Vec::new());
                    block.trims.push(trim);
                    trim = false;
                }
                block.runs.last_mut().unwrap().push(pos);
            }
            if !block.runs.is_empty() {
                file.blocks.push(block);
            }
        }
        if self.d[self.at..].starts_with(&[0, 5, 0]) {
            bail!("unexpected extra VP3 color block");
        }
        Ok(())
    }
}

/// Husqvarna Viking / Pfaff VP3. Preserve complete stitches for the
/// file checker even if a later block or a whole design is missing.
fn read_vp3(d: &[u8]) -> Result<StitchFile> {
    if !d.starts_with(b"%vsm%") {
        bail!("not a VP3 file");
    }
    let mut f = Vp3 { d, at: 6 };
    f.skip_string()?;
    let mut file = StitchFile::default();
    let mut body = f.block(2, &mut file.incomplete)?;
    body.skip_string()?; // notes
    body.take(24)?; // extents, counts and flags
    let designs = body.u8()?;
    if designs == 0 {
        bail!("VP3 file contains no design");
    }
    for _ in 0..designs {
        let result = body.block(3, &mut file.incomplete)
            .and_then(|mut design| design.read_design(&mut file));
        if let Err(e) = result {
            if file.blocks.is_empty() {
                return Err(e);
            }
            file.incomplete = true;
            break;
        }
    }
    if body.d[body.at..].starts_with(&[0, 3, 0]) {
        file.incomplete = true;
    }
    if file.incomplete {
        file.notes.push("The VP3 file is damaged or cut short. Some stitches may be missing.".into());
    }
    Ok(file)
}

/// Read bytes from a local machine file, including its companion thread
/// chart when present. Callers such as Browse can limit the file read.
pub fn read_stitch_file_at(data: &[u8], path: &std::path::Path) -> Result<StitchFile> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or_default();
    let mut file = read_stitch_file(data, ext)?;
    if ext.eq_ignore_ascii_case("exp") {
        inf::apply(path, &mut file.blocks);
    }
    Ok(file)
}

/// Read a machine file by extension, without consulting the filesystem.
pub fn read_stitch_file(data: &[u8], ext: &str) -> Result<StitchFile> {
    let mut file = read_any(data, ext)?;
    file.opened = true;
    Ok(file)
}

fn read_any(data: &[u8], ext: &str) -> Result<StitchFile> {
    match ext.to_ascii_lowercase().as_str() {
        "pes" => {
            if !data.starts_with(b"#PES") {
                bail!("not a PES file");
            }
            let Some(off) = i32le(data, 8) else {
                bail!("PES header is truncated")
            };
            let Ok(off) = usize::try_from(off) else {
                bail!("PES header points before the start of the file")
            };
            read_pec_with(data, off, pes_threads(data))
        }
        "pec" => read_pec(data, 8),
        "dst" => read_dst(data),
        "exp" => {
            let (blocks, notes, incomplete) = read_exp_like(data, 0x04, &[]);
            Ok(StitchFile {
                name: String::new(),
                blocks,
                notes,
                incomplete,
                opened: false,
            })
        }
        "jef" => read_jef(data),
        "vp3" => read_vp3(data),
        "zhs" => zhs::read(data),
        #[cfg(feature = "cse")]
        "cse" => super::cse::read_cse(data),
        #[cfg(not(feature = "cse"))]
        "cse" => bail!("this build doesn't read .cse files (PES, PEC, DST, EXP, JEF, VP3 and ZHS are supported)"),
        other => {
            bail!("can't read .{other} files (PES, PEC, DST, EXP, JEF, VP3, ZHS and CSE are supported)")
        }
    }
}

/// An SVG (mm units, origin at the design's center) with one manual-stitch
/// path per run, so the design can be moved, scaled and recolored as objects.
pub fn to_svg(f: &StitchFile) -> String {
    to_svg_in_group(f, None, false)
}

/// [`to_svg`], with the color blocks inside one group of this id: a file
/// placed in another design comes in as one thing, under its own name.
pub fn to_svg_grouped(f: &StitchFile, group: &str) -> String {
    to_svg_in_group(f, Some(group), false)
}

/// Import a machine file into the editor. A chart may call for the same
/// thread again later, or even a stop followed by that same thread.
pub fn import_svg(f: &StitchFile, ext: &str, group: Option<&str>) -> String {
    let preserve_changes = ext.eq_ignore_ascii_case("exp") || ext.eq_ignore_ascii_case("dst");
    to_svg_in_group(f, group, preserve_changes)
}

fn to_svg_in_group(f: &StitchFile, group: Option<&str>, preserve_changes: bool) -> String {
    // Preserve the order when the same display color stands for
    // different VP3 threads. An exact repeat can still be grouped.
    let mut threads = std::collections::HashMap::new();
    // (Nor can an appliqué's steps be sewn in another order.)
    let steps = f.blocks.iter().any(|b| b.step.is_some());
    let preserve_changes = preserve_changes || steps || f.blocks.iter().any(|b| {
        let Some(t) = &b.vp3 else { return false };
        threads.insert(b.color, t).is_some_and(|previous| previous != t)
    });
    let mut b = crate::geom::Bounds::empty();
    for p in f.blocks.iter().flat_map(|b| b.runs.iter().flatten()) {
        b.add(*p);
    }
    // Stitches sit on whole 0.1 mm units: so does the center, or every
    // coordinate would be written (rounded) half a unit off.
    let c = b.center();
    let c = P::new(c.x.round(), c.y.round());
    let (w, h) = ((b.width() / 10.0).max(1.0), (b.height() / 10.0).max(1.0));
    // A newly opened design can use listed order. A placed design must
    // respect the host's settings, so pin only the returns to a thread.
    let mut seen = std::collections::HashSet::new();
    let repeated = preserve_changes && group.is_none()
        && f.blocks.iter().any(|b| b.given && !seen.insert(b.color));
    let settings = if repeated { r#" data-zigzag="group=0""# } else { "" };
    let mut s = String::new();
    let _ = writeln!(
        s,
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w:.2}mm" height="{h:.2}mm" viewBox="{:.2} {:.2} {w:.2} {h:.2}"{settings}>"#,
        (b.min.x - c.x) / 10.0,
        (b.min.y - c.y) / 10.0
    );
    if let Some(id) = group {
        let _ = writeln!(s, r#"  <g id="{}">"#, attr_escape(id));
    }
    // A placed file of one run is one object: it has no name of its own (so
    // it's called what its group, the file, is), and no color group.
    let runs: usize = f.blocks.iter().map(|b| b.runs.len()).sum();
    if group.is_some() && runs == 1 {
        for blk in &f.blocks {
            for run in &blk.runs {
                let _ = writeln!(
                    s,
                    r##"    <path id="manual" d="{}" fill="none" stroke="#{:02x}{:02x}{:02x}" stroke-width="0.4"{}/>"##,
                    path_d(run, c),
                    blk.color[0],
                    blk.color[1],
                    blk.color[2],
                    if f.opened {
                        blk.thread_attributes()
                    } else {
                        String::new()
                    }
                );
            }
        }
        s.push_str("  </g>\n</svg>\n");
        return s;
    }
    for (bi, blk) in f.blocks.iter().enumerate() {
        let col = format!(
            "#{:02x}{:02x}{:02x}",
            blk.color[0], blk.color[1], blk.color[2]
        );
        let _ = writeln!(s, r#"  <g id="color_{}">"#, bi + 1);
        let original = if f.opened {
            blk.thread_attributes()
        } else {
            String::new()
        };
        let pin = preserve_changes && group.is_some() && blk.given && !seen.insert(blk.color);
        // A change to the very same thread is still a deliberate stop,
        // whatever the format: to lay or trim an appliqué's cloth, say.
        let stop = f.blocks.get(bi + 1).is_some_and(|b| b.color == blk.color);
        for (ri, run) in blk.runs.iter().enumerate() {
            let keep = if pin && ri == 0 { "_keep=1" } else { "" };
            let cut = if blk.vp3.is_some() && ri > 0 && blk.trims.get(ri) == Some(&true) {
                "_trimbefore"
            } else {
                ""
            };
            let end = if stop && ri + 1 == blk.runs.len() { "_stop" } else { "" };
            let _ = writeln!(
                s,
                r#"    <path id="stitches_{}_{}_manual{keep}{cut}{end}" d="{}" fill="none" stroke="{col}" stroke-width="0.4"{original}/>"#,
                bi + 1,
                ri + 1,
                path_d(run, c)
            );
        }
        s.push_str("  </g>\n");
    }
    if group.is_some() {
        s.push_str("  </g>\n");
    }
    s.push_str("</svg>\n");
    s
}

/// A run's needle points as a path, in mm from `c` (in 0.1 mm units).
fn path_d(run: &[P], c: P) -> String {
    let mut d = String::new();
    for (k, p) in run.iter().enumerate() {
        let q = *p - c;
        let _ = write!(
            d,
            "{}{:.1},{:.1} ",
            if k == 0 { "M" } else { "L" },
            q.x / 10.0,
            q.y / 10.0
        );
    }
    // A move alone disappears on SVG import. A closed zero-length
    // segment flattens back to exactly one manual needle point.
    if run.len() == 1 {
        d.push_str("l0,0Z");
    }
    d.trim_end().to_string()
}

fn attr_escape(v: &str) -> String {
    v.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::design::{Block, Design, Run};
    use crate::formats::{dst, more, pes};

    /// A stop between two steps in one thread, where the machine waits for
    /// cloth to be laid or trimmed, is still there when a file is opened or
    /// placed, saved, and written again.
    #[test]
    fn a_stop_in_the_same_thread_is_kept_in_every_format() {
        use crate::document::{Document, Placement};
        let mut d = sample();
        d.blocks[1].color = d.blocks[0].color;
        let last = d.blocks.len();
        d.blocks.push(Block { color: [10, 85, 163], runs: d.blocks[1].runs.clone() });
        for ext in ["pes", "pec", "dst", "exp", "jef", "vp3"] {
            let bytes = crate::formats::write_format(&d, ext).unwrap();
            let file = read_stitch_file(&bytes, ext).unwrap();
            let blocks = |d: &Design| d.blocks.iter().map(|b| b.color).collect::<Vec<_>>();
            let sewn: Vec<_> = file.blocks.iter().map(|b| b.color).collect();
            assert_eq!(sewn.len(), last + 1, "{ext}");
            let opened = Document::from_svg(&import_svg(&file, ext, None), "t", None).unwrap();
            assert_eq!(blocks(&opened.plan()), sewn, "{ext} opened");
            let again = Document::from_svg(&opened.to_svg().unwrap(), "t", None).unwrap();
            assert_eq!(blocks(&again.plan()), sewn, "{ext} saved and opened again");
            let mut host = Document::empty();
            host.place_stitch_file(&bytes, ext, "patch", Placement::default()).unwrap();
            assert_eq!(blocks(&host.plan()), sewn, "{ext} placed");
        }
    }

    fn sample() -> Design {
        let run = |pts: &[(f64, f64)]| Run {
            pts: pts.iter().map(|&(x, y)| P::new(x, y)).collect(),
            trim_before: true,
        };
        Design {
            name: "t".into(),
            blocks: vec![
                Block {
                    color: [237, 23, 31],
                    runs: vec![
                        run(&[(-200.0, 0.0), (-150.0, 30.0), (-100.0, 0.0)]),
                        run(&[(50.0, 50.0), (80.0, 50.0)]),
                    ],
                },
                Block {
                    color: [10, 85, 163],
                    runs: vec![run(&[(0.0, -300.0), (40.0, -260.0), (300.0, -300.0)])],
                },
            ],
            ..Design::default()
        }
    }

    /// A design with every way the thread goes on between two pieces: a
    /// jump left uncut (short, and long), a cut before a short move and
    /// before a long one, a stop in the same thread, and a change of
    /// thread.
    fn connectors() -> Design {
        let piece = |x: f64, trim_before: bool| Run {
            pts: (0..6).map(|k| P::new(x + 20.0 * k as f64, if k % 2 == 0 { 0.0 } else { 20.0 })).collect(),
            trim_before,
        };
        let red = [237, 23, 31];
        let blocks = vec![
            Block {
                color: red,
                // (Each begins where the one before ended, and this far on.)
                runs: vec![
                    piece(0.0, false),
                    piece(180.0, false),  // uncut, 8 mm on
                    piece(330.0, true),   // cut, 5 mm on
                    piece(900.0, false),  // uncut, 47 mm on
                    piece(1500.0, true),  // cut, 50 mm on
                ],
            },
            Block { color: red, runs: vec![piece(1700.0, false)] },
            Block { color: [10, 85, 163], runs: vec![piece(1900.0, false)] },
        ];
        // (Planned from shapes: one each.)
        let stitch_shapes = blocks
            .iter()
            .map(|b| b.runs.iter().enumerate().map(|(k, _)| vec![(0, k)]).collect())
            .collect();
        Design { name: "t".into(), blocks, stitch_shapes, ..Design::default() }
    }

    /// What an object says of the thread after it (a cut, or none: a jump
    /// left uncut; a stop) is said in every format, as far as the format
    /// can say it.
    #[test]
    fn cuts_uncut_jumps_and_stops_are_written_in_every_format() {
        let d = connectors();
        for (ext, bytes) in [
            ("pes", pes::write_pes(&d).unwrap()),
            ("pec", pes::write_pec_file(&d)),
            ("dst", dst::write_dst(&d)),
            ("exp", more::write_exp(&d)),
            ("jef", more::write_jef(&d)),
            ("vp3", more::write_vp3(&d).unwrap()),
        ] {
            let f = read_stitch_file(&bytes, ext).unwrap_or_else(|e| panic!("{ext}: {e}"));
            // The stop in the same thread is a block of its own, and the
            // change of thread another.
            assert_eq!(f.blocks.len(), 3, "{ext}: a stop, and a change of thread");
            let trims = &f.blocks[0].trims;
            if ext == "vp3" {
                // (VP3 has no jump: an uncut move is a long stitch, so the
                // two pieces either side of the short one read as one.)
                assert_eq!(trims, &[false, true, false, true], "{ext}");
                continue;
            }
            assert_eq!(trims.len(), 5, "{ext}");
            // The short jump left uncut: not a cut. (PES once wrote every
            // move as a trim's.)
            assert!(!trims[1], "{ext}: an uncut jump isn't a cut");
            // The cut before a short move: a cut. (JEF once left it to the
            // move, which is too short to be taken for one.)
            assert!(trims[2], "{ext}: a cut before a short move is a cut");
            assert!(trims[4], "{ext}: a cut before a long move is a cut");
            // (The long jump left uncut reads as a cut: three jumps in a
            // row are one to a DST or JEF machine, which is all those
            // formats have to say it with, and to this reader in any
            // format.)
            assert!(trims[3], "{ext}");
        }
        // PES and EXP have a trim of their own, so in them the long uncut
        // jump is written as a jump: no trim between the third piece and
        // the fourth.
        use crate::formats::Op;
        let cmds = pes::stream(&d);
        let piece_starts: Vec<usize> = cmds
            .iter()
            .enumerate()
            .filter(|(k, c)| c.op == Op::Stitch && (*k == 0 || cmds[k - 1].op == Op::Jump))
            .map(|(k, _)| k)
            .collect();
        let cut_before = |n: usize| {
            cmds[piece_starts[n - 1]..piece_starts[n]].iter().any(|c| c.op == Op::Trim)
        };
        assert_eq!(
            (1..5).map(cut_before).collect::<Vec<_>>(),
            [false, true, false, true],
            "the commands every writer is given"
        );
        // Brother's PEN (Skitch): a move, with or without its trim.
        use crate::formats::pen;
        let moves: Vec<bool> = pen::stitches(&d)
            .iter()
            .filter(|s| s.cmd & pen::MOVE != 0)
            .map(|s| s.cmd & pen::TRIM != 0)
            .collect();
        assert_eq!(&moves[..4], &[false, true, false, true]);
        // (And one left uncut on purpose is marked to be locked at both
        // ends, as a cut is, for snipping by hand.)
        let tied: Vec<bool> = pen::stitches(&d)
            .iter()
            .filter(|s| s.cmd & pen::MOVE != 0)
            .map(|s| s.cmd & pen::TIE != 0)
            .collect();
        assert_eq!(&tied[..4], &[true, false, true, false]);
        // A Skitch cuts whenever it feeds more than 5 mm, so there only
        // a jump shorter than that stays uncut: locked either side of a
        // feed with no cut (more records than the bare move's one).
        let mut near = connectors();
        near.blocks.truncate(1);
        near.blocks[0].runs.truncate(2);
        for q in &mut near.blocks[0].runs[1].pts {
            q.x -= 60.0;
        }
        near.stitch_shapes = vec![vec![vec![(0, 0)], vec![(0, 1)]]];
        let ss = pen::stitches(&near);
        assert!(ss.iter().any(|s| s.cmd & pen::TIE != 0));
        let bare: Vec<_> = ss
            .iter()
            .cloned()
            .map(|mut s| {
                s.cmd &= !pen::TIE;
                s
            })
            .collect();
        assert!(pen::encode_stitches(&ss).bytes.len() > pen::encode_stitches(&bare).bytes.len());
    }

    /// Every writer's output reads back to the same stitch positions.
    #[test]
    fn writers_round_trip_through_readers() {
        let d = sample();
        for (ext, bytes) in [
            ("pes", pes::write_pes(&d).unwrap()),
            ("dst", dst::write_dst(&d)),
            ("exp", more::write_exp(&d)),
            ("jef", more::write_jef(&d)),
            ("vp3", more::write_vp3(&d).unwrap()),
        ] {
            let f = read_stitch_file(&bytes, ext).unwrap_or_else(|e| panic!("{ext}: {e}"));
            assert_eq!(f.blocks.len(), 2, "{ext}: two colors");
            let pts: Vec<P> = f
                .blocks
                .iter()
                .flat_map(|b| b.runs.iter().flatten().copied())
                .collect();
            for want in [
                P::new(-150.0, 30.0),
                P::new(80.0, 50.0),
                P::new(40.0, -260.0),
                P::new(300.0, -300.0),
            ] {
                assert!(
                    pts.iter().any(|p| p.dist(want) < 0.6),
                    "{ext}: missing {want:?}"
                );
            }
            if ext == "pes" || ext == "jef" {
                assert_ne!(f.blocks[0].color, f.blocks[1].color, "{ext}: colors kept");
            }
            if ext == "vp3" {
                // (VP3 stores the thread's own RGB.)
                let colors: Vec<[u8; 3]> = f.blocks.iter().map(|b| b.color).collect();
                assert_eq!(colors, [[237, 23, 31], [10, 85, 163]]);
            }
        }
    }

    /// `pes` (a version 1 file, as ZigZag writes) with a version 6 header
    /// listing `threads` (number, color, name, maker, line) in front of
    /// its PEC block.
    fn pes_v6(pes: &[u8], threads: &[(&str, [u8; 3], &str, &str, &str)]) -> Vec<u8> {
        let pec = &pes[i32le(pes, 8).unwrap() as usize..];
        let string = |h: &mut Vec<u8>, v: &str| {
            h.push(v.len() as u8);
            h.extend_from_slice(v.as_bytes());
        };
        let mut h = b"#PES0060".to_vec();
        h.extend_from_slice(&[0; 4]); // the PEC block's offset, below
        h.extend_from_slice(&[0; 4]);
        for _ in 0..5 {
            string(&mut h, ""); // name, category, author, keywords, comments
        }
        h.extend_from_slice(&[0; 36]);
        string(&mut h, ""); // the image's name
        h.extend_from_slice(&[0; 24]);
        h.extend_from_slice(&[0; 6]); // no fills, motifs or feathers
        h.extend_from_slice(&(threads.len() as u16).to_le_bytes());
        for (number, c, name, maker, line) in threads {
            string(&mut h, number);
            h.extend_from_slice(c);
            h.extend_from_slice(&[0; 5]);
            string(&mut h, name);
            string(&mut h, maker);
            string(&mut h, line);
        }
        let at = h.len() as u32;
        h[8..12].copy_from_slice(&at.to_le_bytes());
        h.extend_from_slice(pec);
        h
    }

    /// A PES that lists its threads opens in them (not the nearest in
    /// Brother's 64-color palette), with their makers, numbers and names.
    #[test]
    fn a_pes_opens_in_the_threads_its_header_lists() {
        let pes = pes::write_pes(&sample()).unwrap();
        let plain = read_stitch_file(&pes, "pes").unwrap();
        let file = pes_v6(
            &pes,
            &[
                ("1147", [0x9a, 0xb8, 0xd8], "Light Blue", "Madeira", "Madeira Rayon"),
                ("61425", [0x00, 0x51, 0xb3], "R0 G81 B179", "Gunold Poly40", ""),
            ],
        );
        let f = read_stitch_file(&file, "pes").unwrap();
        assert_eq!(f.blocks.len(), 2);
        assert_eq!(f.blocks[0].color, [0x9a, 0xb8, 0xd8]);
        assert_eq!(f.blocks[1].color, [0x00, 0x51, 0xb3]);
        assert_eq!(
            f.blocks[0].thread,
            Some(FileThread {
                brand: "Madeira Rayon".into(),
                number: "1147".into(),
                name: "Light Blue".into()
            })
        );
        // (A "name" that is only the color is none.)
        let t = f.blocks[1].thread.as_ref().unwrap();
        assert_eq!((t.brand.as_str(), t.number.as_str(), t.name.as_str()), ("Gunold Poly40", "61425", ""));
        // The stitches are the same either way.
        for (a, b) in f.blocks.iter().zip(&plain.blocks) {
            assert_eq!(a.runs, b.runs);
        }
        // Without a list, the palette's, given but unnamed.
        assert!(plain.blocks.iter().all(|b| b.given && b.thread.is_none()));
        // Fewer threads listed than colors: one for each PEC color, in the
        // order the colors first come (both blocks are the same color here,
        // so they share the one thread).
        let mut same = sample();
        same.blocks[1].color = same.blocks[0].color;
        let file = pes_v6(&pes::write_pes(&same).unwrap(), &[("1147", [0x9a, 0xb8, 0xd8], "Light Blue", "Madeira", "")]);
        let f = read_stitch_file(&file, "pes").unwrap();
        assert!(f.blocks.iter().all(|b| b.color == [0x9a, 0xb8, 0xd8]));
        // A header cut short is read as having no list.
        let cut = &file[..30];
        assert!(pes_threads(cut).is_empty());
    }

    /// An opened design keeps each object's thread as the file gave it:
    /// named by it, put back in it after recoloring, saved with it.
    #[test]
    fn an_opened_design_keeps_its_files_threads() {
        let file = pes_v6(
            &pes::write_pes(&sample()).unwrap(),
            &[
                ("1147", [0x9a, 0xb8, 0xd8], "Light Blue", "Madeira", "Rayon"),
                ("1800", [0x10, 0x10, 0x10], "Black", "Madeira", "Rayon"),
            ],
        );
        let f = read_stitch_file(&file, "pes").unwrap();
        let mut doc = crate::document::Document::from_svg(&to_svg(&f), "t", None).unwrap();
        assert!(!doc.recolored_from_file() && !doc.colors_missing_from_file());
        let t = doc.file_thread([0x9a, 0xb8, 0xd8]).unwrap();
        assert_eq!((t.brand.as_str(), t.number.as_str()), ("Madeira Rayon", "1147"));
        // Recolored, it isn't that thread any more; put back, it is.
        let blue: Vec<usize> = (0..doc.shapes.len())
            .filter(|&i| doc.shapes[i].color == [0x9a, 0xb8, 0xd8])
            .collect();
        assert!(!blue.is_empty());
        for &i in &blue {
            doc.shapes[i].color = [200, 0, 0];
        }
        doc.sync().unwrap();
        assert!(doc.file_thread([200, 0, 0]).is_none());
        assert!(doc.recolored_from_file());
        // Saved and opened again, it still knows.
        let mut doc = crate::document::Document::from_svg(&doc.xml, "t", None).unwrap();
        assert!(doc.recolored_from_file());
        assert_eq!(doc.restore_original_colors(), blue.len());
        doc.sync().unwrap();
        let doc = crate::document::Document::from_svg(&doc.xml, "t", None).unwrap();
        assert!(blue.iter().all(|&i| doc.shapes[i].color == [0x9a, 0xb8, 0xd8]));
        assert!(!doc.recolored_from_file());
        assert_eq!(doc.file_threads().len(), 2);
        // A design not from a file has none of this.
        let photo = StitchFile {
            blocks: f.blocks.clone(),
            ..StitchFile::default()
        };
        assert!(!to_svg(&photo).contains(THREAD_ATTR));
    }

    /// A DST gives no colors: they're stand-ins, and that's known.
    #[test]
    fn a_dst_says_it_gave_no_colors() {
        let f = read_stitch_file(&dst::write_dst(&sample()), "dst").unwrap();
        assert!(f.blocks.iter().all(|b| !b.given && b.thread.is_none()));
        let mut doc = crate::document::Document::from_svg(&to_svg(&f), "t", None).unwrap();
        assert!(doc.colors_missing_from_file());
        assert_eq!(doc.restore_original_colors(), 0);
        assert!(!doc.recolored_from_file());
        // A VP3 gives them.
        let f = read_stitch_file(&more::write_vp3(&sample()).unwrap(), "vp3").unwrap();
        assert!(f.blocks.iter().all(|b| b.given));
        let doc = crate::document::Document::from_svg(&to_svg(&f), "t", None).unwrap();
        assert!(!doc.colors_missing_from_file());
    }

    /// A file whose thread texts hold a NUL with padding after it, or a
    /// control character, opens all the same (it did before threads were
    /// kept), with the text up to there.
    #[test]
    fn a_file_with_control_characters_in_its_thread_names_opens() {
        let file = pes_v6(
            &pes::write_pes(&sample()).unwrap(),
            &[
                ("18\u{1}00", [0x10, 0x10, 0x10], "Black\0\u{2}pad", "Madeira\u{7}", "Rayon"),
                ("\u{1b}", [0x9a, 0xb8, 0xd8], "\0\0", "\u{3}", ""),
            ],
        );
        let f = read_stitch_file(&file, "pes").unwrap();
        assert_eq!(
            f.blocks[0].thread,
            Some(FileThread { brand: "Madeira Rayon".into(), number: "1800".into(), name: "Black".into() })
        );
        assert_eq!(f.blocks[1].thread, None);
        let doc = crate::document::Document::from_svg(&to_svg(&f), "t", None).unwrap();
        assert_eq!(doc.file_thread([0x10, 0x10, 0x10]).unwrap().name, "Black");
    }

    #[test]
    fn vp3_shades_survive_an_editable_svg_round_trip() {
        use crate::document::Document;
        let mut d = sample();
        let bytes = [2, 1, 237, 23, 31, 2, 0, 90, 10, 85, 163, 3, 1, 42, 7, 30];
        let t = Vp3Thread::new(&bytes).unwrap();
        d.vp3_threads.insert(0, t.clone());
        let file = read_stitch_file(&more::write_vp3(&d).unwrap(), "vp3").unwrap();
        assert_eq!(file.blocks[0].vp3.as_ref(), Some(&t));
        let doc = Document::from_svg(&to_svg(&file), "t", None).unwrap();
        let saved = doc.to_svg().unwrap();
        let mut reopened = Document::from_svg(&saved, "t", None).unwrap();
        let plan = reopened.plan();
        let out = more::write_vp3(&plan).unwrap();
        assert!(out.windows(bytes.len()).any(|w| w == bytes));
        assert_eq!(plan.vp3_threads.get(&0), Some(&t));
        assert_ne!(plan.vp3_threads.get(&1), Some(&t));

        // Neither changing a plan's colour nor recolouring the source
        // should reintroduce the old shades at export.
        let mut changed = plan;
        changed.blocks[0].color = [4, 5, 6];
        let out = more::write_vp3(&changed).unwrap();
        assert!(!out.windows(bytes.len()).any(|w| w == bytes));
        for shape in &mut reopened.shapes {
            shape.color = [4, 5, 6];
        }
        assert!(reopened.plan().vp3_threads.is_empty());
    }

    #[test]
    fn vp3_changes_survive_matching_first_shades() {
        use crate::document::{Document, Placement};
        // Two runs in the first block, then the same displayed colour
        // with a different second shade and weight.
        let mut d = sample();
        d.blocks[1].color = d.blocks[0].color;
        for i in 0..2 {
            let bytes = [2, 1, 237, 23, 31, 2, 0, 90, i, 85, 163, 3, 1, 42, 7, 30 + i];
            d.vp3_threads.insert(i as usize, Vp3Thread::new(&bytes).unwrap());
        }
        let input = more::write_vp3(&d).unwrap();
        let file = read_stitch_file(&input, "vp3").unwrap();
        let opened = Document::from_svg(&import_svg(&file, "vp3", None), "t", None).unwrap();
        let mut placed = Document::empty();
        placed.place_stitch_file(&input, "vp3", "t", Placement::default()).unwrap();
        for doc in [opened, placed] {
            let saved = doc.to_svg().unwrap();
            let reopened = Document::from_svg(&saved, "t", None).unwrap();
            for plan in [doc.plan(), reopened.plan()] {
                assert_eq!(plan.blocks.len(), 2);
                assert_eq!(plan.vp3_threads, d.vp3_threads);
                let out = more::write_vp3(&plan).unwrap();
                let back = read_stitch_file(&out, "vp3").unwrap();
                assert_eq!(back.blocks.len(), 2);
                for (i, b) in back.blocks.iter().enumerate() {
                    assert_eq!(b.vp3.as_ref(), d.vp3_threads.get(&i));
                }
            }
        }
    }

    fn single_vp3(weight: u8) -> (Vp3Thread, Vec<u8>) {
        let t = Vp3Thread::new(&[2, 1, 237, 23, 31, 2, 0, 90, 10, 85, 163, 3, 1, 42, 7, weight]).unwrap();
        let mut d = sample();
        d.blocks.truncate(1);
        d.blocks[0].runs = vec![Run {
            trim_before: false,
            pts: (0..20).map(|i| P::new(i as f64 * 10., 0.)).collect(),
        }];
        d.vp3_threads.insert(0, t.clone());
        (t, more::write_vp3(&d).unwrap())
    }

    fn assert_vp3_records(doc: &crate::document::Document, expected: &[Vp3Thread]) {
        let reopened = crate::document::Document::from_svg(&doc.to_svg().unwrap(), "t", None).unwrap();
        for d in [doc, &reopened] {
            let plan = d.plan();
            let out = crate::formats::write_format_with(&plan, "vp3", &d.settings.export_options()).unwrap();
            let file = read_stitch_file(&out, "vp3").unwrap();
            assert_eq!(file.blocks.len(), expected.len());
            for (block, record) in file.blocks.iter().zip(expected) {
                assert_eq!(block.vp3.as_ref(), Some(record));
            }
        }
    }

    #[test]
    fn vp3_placements_use_thread_identity_even_without_an_imported_stop() {
        use crate::document::{Document, Placement};
        let (a, first) = single_vp3(30);
        let (b, second) = single_vp3(31);
        let mut d = Document::empty();
        for (k, bytes) in [&first, &second, &first].into_iter().enumerate() {
            let ids = d.place_stitch_file(bytes, "vp3", "track", Placement::default()).unwrap();
            d.transform(&ids, crate::geom::translation(P::new(0., k as f64 * 100.))).unwrap();
            if k == 1 {
                assert_vp3_records(&d, &[a.clone(), b.clone()]);
            }
        }
        // The two matching records can still be grouped around the other thread.
        assert_vp3_records(&d, &[a, b]);
    }

    #[test]
    fn a_drawn_object_in_a_vp3_thread_color_sews_with_that_thread() {
        use crate::document::Document;
        let (t, data) = single_vp3(30);
        let file = read_stitch_file(&data, "vp3").unwrap();
        let svg = import_svg(&file, "vp3", None);
        // Lettering or a drawing added later, in the file's thread color.
        let drawn = r##"<path id="drawn" d="M0,30 L20,30" fill="none" stroke="#ed171f"/></svg>"##;
        let svg = svg.replacen("</svg>", drawn, 1);
        let d = Document::from_svg(&svg, "t", None).unwrap();
        assert_eq!(d.shapes.len(), 2);
        assert_eq!(d.plan().blocks.len(), 1, "no color change between identical threads");
        assert_vp3_records(&d, &[t]);
    }

    /// Whatever is sewn in a file's color, it's the file's thread: there
    /// are as many blocks as in the same design without the records.
    #[test]
    fn vp3_records_add_no_stops_between_threads_that_are_alike() {
        use crate::document::{Document, Placement};
        let run = |y: f64| Run {
            trim_before: false,
            pts: (0..20).map(|i| P::new(i as f64 * 10., y)).collect(),
        };
        let record = |c: [u8; 3]| Vp3Thread::new(&[1, 0, c[0], c[1], c[2], 0, 0, 0, 7, 30]).unwrap();
        let mut d = sample();
        for (i, y) in [0., 100.].into_iter().enumerate() {
            d.blocks[i].runs = vec![run(y)];
            d.vp3_threads.insert(i, record(d.blocks[i].color));
        }
        let file = read_stitch_file(&more::write_vp3(&d).unwrap(), "vp3").unwrap();
        for extra in [
            // An object whose outline is another thread than its fill.
            r##"<rect id="both" x="0" y="20" width="9" height="9" fill="#ed171f" stroke="#0a55a3" stroke-width="1"/>"##,
            // A multicolor satin, then one in the color it ends on.
            r##"<path id="two_satin" d="M0,20 L20,20" fill="none" stroke="#ed171f" stroke-width="4" data-zigzag="colors=ED171F+0A55A3"/>
                <path id="one_satin" d="M0,30 L20,30" fill="none" stroke="#0a55a3" stroke-width="4"/>"##,
        ] {
            let svg = import_svg(&file, "vp3", None).replacen("</svg>", &format!("{extra}</svg>"), 1);
            for group in [true, false] {
                let [with, without] = [svg.clone(), svg.replace(VP3_ATTR, "data-other")].map(|svg| {
                    let mut d = Document::from_svg(&svg, "t", None).unwrap();
                    d.settings.group_colors = group;
                    d.plan()
                });
                assert_eq!(with.blocks.len(), without.blocks.len(), "{group} {extra}");
                for (i, b) in with.blocks.iter().enumerate() {
                    let t = with.vp3_threads.get(&i).map(|t| t.color());
                    assert_eq!(t, Some(b.color), "{group} {i} {extra}");
                }
            }
        }

        // Two files, each with its own red: what's drawn in red is sewn
        // with the first's. What was removed has no say, live or reopened.
        let (_, first) = single_vp3(30);
        let (_, second) = single_vp3(31);
        let file = read_stitch_file(&first, "vp3").unwrap();
        let drawn = r##"<path id="drawn" d="M0,30 L20,30" fill="none" stroke="#ed171f"/></svg>"##;
        let svg = import_svg(&file, "vp3", None).replacen("</svg>", drawn, 1);
        let mut d = Document::from_svg(&svg, "t", None).unwrap();
        let ids = d.place_stitch_file(&second, "vp3", "b", Placement::default()).unwrap();
        assert_eq!(d.plan().blocks.len(), 2);
        d.delete_many(&ids).unwrap();
        assert_eq!(d.plan().blocks.len(), 1);
        let reopened = Document::from_svg(&d.to_svg().unwrap(), "t", None).unwrap();
        assert_eq!(reopened.plan().vp3_threads, d.plan().vp3_threads);
    }

    #[test]
    fn vp3_files_with_identical_records_group_like_any_other_file() {
        let record = |b: u8| Vp3Thread::new(&[2, 1, 237, 23, 31, 2, 0, 90, b, 85, 163, 3, 1, 42, 7, 30]).unwrap();
        let mut d = sample();
        d.blocks.push(d.blocks[0].clone());
        d.vp3_threads.insert(0, record(10));
        d.vp3_threads.insert(1, Vp3Thread::new(&[1, 0, 10, 85, 163, 0, 0, 0, 7, 30]).unwrap());
        d.vp3_threads.insert(2, record(10));
        let file = read_stitch_file(&more::write_vp3(&d).unwrap(), "vp3").unwrap();
        assert_eq!(file.blocks.len(), 3);
        let svg = import_svg(&file, "vp3", None);
        assert!(!svg.contains("group=0"), "{svg}");
        // A record that differs for the same color still keeps its stops.
        d.vp3_threads.insert(2, record(11));
        let file = read_stitch_file(&more::write_vp3(&d).unwrap(), "vp3").unwrap();
        assert!(import_svg(&file, "vp3", None).contains("group=0"));
    }

    #[test]
    fn vp3_pieces_inherit_the_run_thread() {
        use crate::document::{Document, Pathfinder, Placement};
        let (t, data) = single_vp3(30);
        let mut d = Document::empty();
        let ids = d.place_stitch_file(&data, "vp3", "track", Placement::default()).unwrap();
        let mut cut = d.clone();
        let c = d.plan().bounds().center();
        cut.knife(&ids, &[c - P::new(0., 100.), c + P::new(0., 100.)]).unwrap();
        let r = d.erase_paths(&ids, &|p| (p.x - c.x).abs() < 10., 1.).unwrap();
        d.run_pathfinder(&[r.objects], Pathfinder::Divide).unwrap();
        for doc in [cut, d] {
            assert_eq!(doc.shapes.len(), 2);
            assert_eq!(doc.to_svg().unwrap().matches(VP3_ATTR).count(), 2);
            assert_vp3_records(&doc, std::slice::from_ref(&t));
        }
    }

    #[test]
    fn vp3_repair_joins_only_identical_threads_and_reindexes_later_records() {
        use crate::formats::repair;
        let mut d = sample();
        d.blocks = vec![d.blocks[0].clone(); 4];
        let record = |weight| Vp3Thread::new(&[1, 0, 237, 23, 31, 0, 0, 0, 7, weight]).unwrap();
        for (i, w) in [30, 30, 40, 50].into_iter().enumerate() {
            d.vp3_threads.insert(i, record(w));
        }
        let input = more::write_vp3(&d).unwrap();
        let checked = repair::check(&input, "vp3").unwrap();
        assert_eq!(checked.original.vp3_threads, d.vp3_threads);
        let fixed = read_stitch_file(&checked.write("vp3").unwrap(), "vp3").unwrap();
        assert_eq!(fixed.blocks.len(), 3);
        for (b, w) in fixed.blocks.iter().zip([30, 40, 50]) {
            assert_eq!(b.vp3, Some(record(w)));
        }
    }

    #[test]
    fn vp3_numeric_threads_survive_a_plan_file() {
        use crate::formats::{ExportOptions, plan};
        let mut d = sample();
        let opt = ExportOptions::default();
        let plain = plan::write(&d, &opt);
        let record = Vp3Thread::new(&[2, 1, 10, 85, 163, 2, 0, 90, 0, 0, 0, 1, 0, 2, 7, 30]).unwrap();
        d.vp3_threads.insert(1, record);
        let bytes = plan::write(&d, &opt);
        let (back, _) = plan::read(&bytes).unwrap();
        assert_eq!(more::write_vp3(&back).unwrap(), more::write_vp3(&d).unwrap());
        assert_eq!(plan::write(&back, &opt), bytes);
        assert!(plan::read(&plain).unwrap().0.vp3_threads.is_empty());
        for n in plain.len()..bytes.len() {
            assert!(plan::read(&bytes[..n]).is_err());
        }
        // The first block has no record. The second has a four-byte
        // length before its shade count, transition and first RGB.
        let mut damaged = bytes.clone();
        damaged[plain.len() + 8] = 255;
        assert!(plan::read(&damaged).is_err());
        let mut mismatched = bytes;
        mismatched[plain.len() + 10] ^= 1;
        assert!(plan::read(&mismatched).is_err());
        d.blocks[1].color = [1, 2, 3];
        assert!(plan::read(&plan::write(&d, &opt)).unwrap().0.vp3_threads.is_empty());
    }

    #[test]
    fn malformed_vp3_records_are_ignored_in_svg() {
        assert!(Vp3Thread::parse("not base64!").is_none());
        assert!(Vp3Thread::parse("AgAAAA==").is_none());
        assert!(Vp3Thread::parse(&"A".repeat(2052)).is_none());
        assert!(Vp3Thread::new(&[0; 4]).is_none());
        assert!(Vp3Thread::new(&[1; 11]).is_none());
    }

    #[test]
    fn original_threads_read_back_as_written() {
        for o in [
            OriginalThread::default(),
            OriginalThread { color: Some([1, 2, 3]), ..Default::default() },
            OriginalThread {
                color: Some([255, 0, 16]),
                vp3: None,
                step: None,
                thread: Some(FileThread {
                    brand: "Isacord".into(),
                    number: "0700".into(),
                    name: "Bright; White".into(),
                }),
            },
        ] {
            assert_eq!(OriginalThread::parse(&o.format()), Some(o));
        }
        assert_eq!(OriginalThread::parse("nonsense"), None);
    }

    #[test]
    fn reopening_and_exporting_a_file_keeps_every_stitch_in_place() {
        let mut d = sample();
        // An odd width: the artwork's center falls on a half unit.
        d.blocks[1].runs[0].pts.push(P::new(301.0, -297.0));
        let f = read_stitch_file(&dst::write_dst(&d), "dst").unwrap();
        let doc = crate::document::Document::from_svg(&to_svg(&f), "t", None).unwrap();
        let g = read_stitch_file(&dst::write_dst(&doc.plan()), "dst").unwrap();
        let pts = |f: &StitchFile| -> Vec<P> {
            f.blocks
                .iter()
                .flat_map(|b| b.runs.iter().flatten().copied())
                .collect()
        };
        let (a, b) = (pts(&f), pts(&g));
        let bounds = |v: &[P]| {
            let mut b = crate::geom::Bounds::empty();
            v.iter().for_each(|p| b.add(*p));
            b
        };
        let shift = bounds(&b).min - bounds(&a).min;
        for p in &a {
            assert!(
                b.iter().any(|q| (*q - shift).dist(*p) < 1e-6),
                "{p:?} moved (shift {shift:?})"
            );
        }
    }

    /// Where the PEC stitch block starts in a PES file.
    fn pec_stitch_block(pes: &[u8]) -> usize {
        let g = i32le(pes, 8).unwrap() as usize + 512;
        assert_eq!(&pes[g + 5..g + 8], &[0x31, 0xFF, 0xF0]);
        g
    }

    /// Absolute positions of every PEC move from `k`, starting at the origin.
    fn pec_positions(d: &[u8], mut k: usize) -> Vec<(i32, i32)> {
        let (mut x, mut y, mut out) = (0, 0, Vec::new());
        while d[k] != 0xFF {
            if d[k] == 0xFE && d[k + 1] == 0xB0 {
                k += 3;
                continue;
            }
            let mut delta = [0i32; 2];
            for v in &mut delta {
                if d[k] & 0x80 != 0 {
                    *v = signed12(u16::from_be_bytes([d[k], d[k + 1]]));
                    k += 2;
                } else {
                    *v = signed7(d[k]);
                    k += 1;
                }
            }
            x += delta[0];
            y += delta[1];
            out.push((x, y));
        }
        out
    }

    /// A Brother machine reads the design box offset from the first two
    /// words of the stitch block, decodes stitches after them and only sews
    /// what lies inside the box. Every stitch must land inside it.
    #[test]
    fn pes_stitches_lie_inside_the_design_box_a_brother_machine_reads() {
        let pes = pes::write_pes(&sample()).unwrap();
        let g = pec_stitch_block(&pes);
        let w = u16::from_le_bytes([pes[g + 8], pes[g + 9]]) as i32;
        let h = u16::from_le_bytes([pes[g + 10], pes[g + 11]]) as i32;
        let word = |at: usize| u16::from_be_bytes([pes[at], pes[at + 1]]);
        assert_eq!(word(g + 16) & 0xF000, 0x9000, "x offset word");
        assert_eq!(word(g + 18) & 0xF000, 0x9000, "y offset word");
        let (left, top) = (-signed12(word(g + 16)), -signed12(word(g + 18)));
        let pts = pec_positions(&pes, g + 20);
        assert!(!pts.is_empty());
        let min_x = pts.iter().map(|p| p.0).min().unwrap();
        let min_y = pts.iter().map(|p| p.1).min().unwrap();
        assert_eq!(
            (left, top),
            (min_x, min_y),
            "box corner is the top-left stitch"
        );
        for &(x, y) in &pts {
            assert!(
                (left..=left + w).contains(&x) && (top..=top + h).contains(&y),
                "({x}, {y}) is outside the box ({left}, {top}) {w}x{h}"
            );
        }
    }

    /// PES files written before the box offset was added still open with
    /// every stitch in the same place.
    #[test]
    fn reads_pes_written_without_the_design_box_offset() {
        let new = pes::write_pes(&sample()).unwrap();
        let g = pec_stitch_block(&new);
        let mut old = new.clone();
        old.drain(g + 16..g + 20);
        let len = u32::from_le_bytes([old[g + 2], old[g + 3], old[g + 4], 0]) - 4;
        old[g + 2..g + 5].copy_from_slice(&len.to_le_bytes()[..3]);
        let a = read_stitch_file(&new, "pes").unwrap();
        let b = read_stitch_file(&old, "pes").unwrap();
        assert_eq!(a.blocks.len(), b.blocks.len());
        for (x, y) in a.blocks.iter().zip(&b.blocks) {
            assert_eq!(x.runs, y.runs);
        }
    }

    /// A VP3 cut short anywhere, or with a byte gone wrong, is an error or
    /// a partial design: never a crash.
    #[test]
    fn a_damaged_vp3_is_an_error_not_a_crash() {
        let good = more::write_vp3(&sample()).unwrap();
        // Whole: nothing to say about it. Cut short in its second thread:
        // the first is there, and it says the end is missing.
        let whole = read_stitch_file(&good, "vp3").unwrap();
        assert_eq!((whole.blocks.len(), whole.notes.len()), (2, 0));
        let cut = read_stitch_file(&good[..good.len() - 6], "vp3").unwrap();
        assert!(!cut.blocks.is_empty());
        assert_eq!(cut.blocks[0].runs, whole.blocks[0].runs);
        assert!(
            cut.notes.iter().any(|n| n.contains("cut short")),
            "{:?}",
            cut.notes
        );
        for n in 0..good.len() {
            if let Ok(partial) = read_stitch_file(&good[..n], "vp3") {
                assert!(partial.incomplete && !partial.notes.is_empty(), "silent truncation at {n}");
            }
        }
        let second = good.windows(3).enumerate().filter(|(_, w)| *w == [0, 5, 0]).nth(1).unwrap().0;
        let short = &good[..second];
        let partial = read_stitch_file(short, "vp3").unwrap();
        assert_eq!(partial.blocks.len(), 1);
        let mut doc = crate::document::Document::empty();
        // The editor opens as much as there is, and knows it isn't all.
        doc.place_stitch_file(short, "VP3", "part", Default::default()).unwrap();
        assert!(!doc.shapes.is_empty() && doc.incomplete);
        doc.place_stitch_file(&good, "vp3", "whole", Default::default()).unwrap();
        assert!(!doc.incomplete);
        // A code that isn't known loses only itself.
        let find = |pat: [u8; 3]| good.windows(3).position(|w| w == pat).unwrap() + 3;
        let at = find([0x0A, 0xF6, 0x00]);
        let mut odd = good.clone();
        odd.splice(at..at, [0x80, 0x44]);
        // (The thread's block and its stitches' are two bytes longer.)
        for length in [find([0, 5, 0]), at - 7] {
            let n = u32::from_be_bytes(odd[length..length + 4].try_into().unwrap()) + 2;
            odd[length..length + 4].copy_from_slice(&n.to_be_bytes());
        }
        let read = read_stitch_file(&odd, "vp3").unwrap();
        assert!(read.incomplete);
        assert_eq!(read.blocks[0].runs, whole.blocks[0].runs);
        for at in 0..good.len() {
            for v in [0x00, 0x7F, 0x80, 0xFF] {
                let mut bad = good.clone();
                bad[at] = v;
                let _ = read_stitch_file(&bad, "vp3");
            }
        }
        assert!(read_stitch_file(b"#PES0001", "vp3").is_err());
    }

    /// Real VP3 files (a folder named by ZIGZAG_VP3_DIR, not kept in the
    /// repo): each reads to the stitch count and the box its own header
    /// gives. `cargo test real_vp3 -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn real_vp3_files_read_to_what_their_headers_say() {
        let Some(dir) = std::env::var_os("ZIGZAG_VP3_DIR") else {
            return;
        };
        let be = |d: &[u8], at: usize| {
            i32::from_be_bytes(d[at..at + 4].try_into().unwrap()) as f64 / 100.0
        };
        let mut seen = 0;
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let path = e.path();
            if !path
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("vp3"))
            {
                continue;
            }
            let d = std::fs::read(&path).unwrap();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            let f = read_stitch_file(&d, "vp3").unwrap_or_else(|e| panic!("{name}: {e}"));
            // The header: two strings, then right, top, left, bottom
            // (y up, thousandths of a mm) and the stitch count.
            let s1 = 6 + 2 + u16::from_be_bytes([d[6], d[7]]) as usize + 7;
            let at = s1 + 2 + u16::from_be_bytes([d[s1], d[s1 + 1]]) as usize;
            let (right, top, left, bottom) =
                (be(&d, at), be(&d, at + 4), be(&d, at + 8), be(&d, at + 12));
            let count = (be(&d, at + 16) * 100.0) as usize;
            let threads = d[at + 21] as usize;
            let mut b = crate::geom::Bounds::empty();
            let mut n = 0;
            for p in f.blocks.iter().flat_map(|b| b.runs.iter().flatten()) {
                b.add(*p);
                n += 1;
            }
            let runs: usize = f.blocks.iter().map(|b| b.runs.len()).sum();
            println!(
                "{name}: {} threads (header {threads}) {:?}, {runs} runs, {n} points (header {count} stitches)\n  read  x {:.1}..{:.1}  y {:.1}..{:.1}\n  header x {left:.1}..{right:.1}  y {:.1}..{:.1}",
                f.blocks.len(),
                f.blocks.iter().map(|b| b.color).collect::<Vec<_>>(),
                b.min.x,
                b.max.x,
                b.min.y,
                b.max.y,
                -top,
                -bottom,
            );
            assert_eq!(f.blocks.len(), threads, "{name}: threads");
            for (got, want) in [
                (b.min.x, left),
                (b.max.x, right),
                (b.min.y, -top),
                (b.max.y, -bottom),
            ] {
                assert!((got - want).abs() <= 1.0, "{name}: {got} for {want}");
            }
            seen += 1;
        }
        assert!(seen > 0, "no VP3 files in ZIGZAG_VP3_DIR");
    }

    #[test]
    fn a_negative_pec_offset_is_an_error_not_a_crash() {
        let mut f = b"#PES0001".to_vec();
        f.extend_from_slice(&(-8i32).to_le_bytes());
        f.extend_from_slice(&[0; 32]);
        assert!(read_stitch_file(&f, "pes").is_err());
    }

    #[test]
    fn imported_file_becomes_editable_document() {
        let bytes = pes::write_pes(&sample()).unwrap();
        let f = read_stitch_file(&bytes, "pes").unwrap();
        let svg = to_svg(&f);
        let doc = crate::document::Document::from_svg(&svg, "t", None).unwrap();
        assert!(
            doc.shapes
                .iter()
                .all(|s| s.params.kind == Some(crate::params::Kind::Manual))
        );
        let d = doc.plan();
        assert!(d.stitch_count() >= 8);
        assert_eq!(d.blocks.len(), 2);
    }

    #[test]
    fn single_byte_pec_end_marker_stops_before_nonzero_thumbnail_bytes() {
        let mut bytes = pes::write_pes(&sample()).unwrap();
        let g = pec_stitch_block(&bytes);
        let baseline = read_stitch_file(&bytes, "pes").unwrap();
        // Walk PEC stitch records to find the 0xFF end marker.
        let mut k = g + 20;
        while bytes[k] != 0xFF {
            if bytes[k] == 0xFE && bytes[k + 1] == 0xB0 {
                k += 3;
                continue;
            }
            for _ in 0..2 {
                k += if bytes[k] & 0x80 != 0 { 2 } else { 1 };
            }
        }
        // Replace the byte after 0xFF with non-zero thumbnail bytes that would
        // decode as stitches if 0xFF alone didn't stop the loop.
        bytes[k + 1] = 0x10;
        if k + 2 < bytes.len() {
            bytes[k + 2] = 0x10;
        }
        let parsed = read_stitch_file(&bytes, "pes").unwrap();
        assert!(parsed.notes.is_empty(), "{:?}", parsed.notes);
        assert_eq!(parsed.blocks.len(), baseline.blocks.len());
        for (a, b) in parsed.blocks.iter().zip(&baseline.blocks) {
            assert_eq!(a.runs, b.runs);
        }
    }

    #[test]
    fn vp3_names_distinguish_identical_numeric_threads_in_all_outputs() {
        use crate::document::Document;
        use crate::formats::{ExportOptions, plan, repair};
        let mut d = sample();
        let (mut t, _) = single_vp3(30);
        for (i, label) in ["005", "006"].into_iter().enumerate() {
            d.blocks[i].color = t.color();
            t.label = Some(FileThread {
                brand: "Thread & Co".into(), number: label.into(), name: "Rouge éclat".into(),
            });
            d.vp3_threads.insert(i, t.clone());
        }
        let check = |bytes: &[u8]| {
            let file = read_stitch_file(bytes, "vp3").unwrap();
            assert_eq!(file.blocks.len(), 2);
            for (i, b) in file.blocks.iter().enumerate() {
                assert_eq!(b.vp3.as_ref(), d.vp3_threads.get(&i));
                assert_eq!(b.thread, d.vp3_threads[&i].label);
            }
            file
        };
        let input = more::write_vp3(&d).unwrap();
        let f = check(&input);
        check(&repair::check_file(f.clone(), "vp3").write("vp3").unwrap());
        let svg = import_svg(&f, "vp3", None);
        let doc = Document::from_svg(&svg, "threads", None).unwrap();
        let doc = Document::from_svg(&doc.to_svg().unwrap(), "threads", None).unwrap();
        let mut design = doc.plan();
        check(&more::write_vp3(&design).unwrap());
        let plan = plan::write(&design, &ExportOptions::default());
        let (from_plan, _) = plan::read(&plan).unwrap();
        check(&more::write_vp3(&from_plan).unwrap());
        assert!(plan::read(&plan[..plan.len() - 1]).is_err());
        design.blocks[0].color = [1, 2, 3];
        let back = read_stitch_file(&more::write_vp3(&design).unwrap(), "vp3").unwrap();
        assert!(back.blocks[0].thread.is_none());
    }

    #[test]
    fn vp3_uses_only_needle_positions_and_keeps_close_trims_and_stops() {
        use crate::document::Document;
        use crate::formats::{ExportOptions, LockStyle};
        let run = |start: f64| Run {
            trim_before: true,
            pts: (0..5).map(|k| P::new(start + 10. * f64::from(k), 10.)).collect(),
        };
        let color = [30, 40, 50];
        let d = Design {
            blocks: vec![
                Block { color, runs: vec![run(30.), run(74.)] },
                Block { color, runs: vec![run(122.)] },
            ],
            ..Default::default()
        };
        let mut opt = ExportOptions::default();
        opt.lock.style = LockStyle::None;
        let input = more::write_vp3_with(&d, &opt).unwrap();
        let f = read_stitch_file(&input, "vp3").unwrap();
        for (given, read) in d.blocks.iter().zip(&f.blocks) {
            assert_eq!(given.runs.len(), read.runs.len());
            for (a, b) in given.runs.iter().zip(&read.runs) {
                assert_eq!(&a.pts, b);
            }
        }
        let mut placed = Document::empty();
        placed.place_stitch_file(&input, "vp3", "trim", Default::default()).unwrap();
        let opened = Document::from_svg(&import_svg(&f, "vp3", None), "trim", None).unwrap();
        for doc in [opened, placed] {
            let back = Document::from_svg(&doc.to_svg().unwrap(), "trim", None).unwrap().plan();
            assert_eq!(back.blocks.len(), 2);
            assert_eq!(back.blocks[0].runs.len(), 2);
            assert!(back.blocks[0].runs[1].trim_before);
        }
    }

    #[test]
    fn vp3_skips_leading_empty_threads_without_shifting_the_palette() {
        let mut d = sample();
        let (t, _) = single_vp3(30);
        d.blocks.insert(0, Block { color: [255; 3], runs: vec![] });
        d.vp3_threads.insert(1, t.clone());
        let back = read_stitch_file(&more::write_vp3(&d).unwrap(), "vp3").unwrap();
        assert_eq!(back.blocks.len(), 2);
        assert_eq!(back.blocks[0].vp3.as_ref(), Some(&t));
        assert_eq!(back.blocks[1].color, d.blocks[2].color);
    }

    #[test]
    fn vp3_reads_each_design_at_its_own_offset() {
        let (_, mut bytes) = single_vp3(30);
        let file = bytes.windows(3).position(|w| w == [0, 2, 0]).unwrap();
        let block = bytes.windows(3).position(|w| w == [0, 3, 0]).unwrap();
        let mut second = bytes[block..].to_vec();
        second[7..11].copy_from_slice(&10000_i32.to_be_bytes());
        bytes[block - 1] = 2;
        bytes.extend(second);
        let length = (bytes.len() - file - 7) as u32;
        bytes[file + 3..file + 7].copy_from_slice(&length.to_be_bytes());
        let f = read_stitch_file(&bytes, "vp3").unwrap();
        assert!(!f.incomplete);
        assert_eq!(f.blocks.len(), 2);
        assert_eq!(f.blocks[1].runs[0][0].x - f.blocks[0].runs[0][0].x, 5.);
    }

    #[test]
    fn vp3_trim_opcode_sets_trim_before() {
        let bytes = more::write_vp3(&sample()).unwrap();
        let f = read_stitch_file(&bytes, "vp3").unwrap();
        assert_eq!(f.blocks[0].trims, vec![false, true]);
        let checked = crate::formats::repair::check_file(f, "vp3");
        assert!(checked.original.blocks[0].runs[1].trim_before);
    }

    #[test]
    fn negative_jef_offset_returns_error() {
        let mut f = (-4i32).to_le_bytes().to_vec();
        f.extend_from_slice(&[0; 128]);
        assert!(read_stitch_file(&f, "jef").is_err());
    }
}

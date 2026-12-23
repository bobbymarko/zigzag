//! Brother PES (version 1) and its embedded PEC stitch block.
//!
//! Byte layout ported from pyembroidery's PesWriter/PecWriter/PecGraphics
//! (MIT License, Copyright (c) 2018 Tatarize).

use super::pec_data::PEC_ICON_BLANK;
use crate::params::AppliqueStep;
use super::{
    Cmd, ExportOptions, Op, StreamOptions, commands, nearest_index, pec_palette, stream_bounds,
};
use crate::design::Design;
use crate::geom::Bounds;

pub const MAX_STEP: f64 = 2047.0;

pub fn stream(d: &Design) -> Vec<Cmd> {
    stream_with(d, &ExportOptions::default())
}

pub fn stream_with(d: &Design, opt: &ExportOptions) -> Vec<Cmd> {
    commands(d, &StreamOptions::new(opt, 120.0))
}

pub fn write_pes(d: &Design) -> anyhow::Result<Vec<u8>> {
    write_pes_with(d, &ExportOptions::default())
}

pub fn write_pes_with(d: &Design, opt: &ExportOptions) -> anyhow::Result<Vec<u8>> {
    pes_file_from_stream(d, &stream_with(d, opt))
}

pub(super) fn pes_file_from_stream(d: &Design, cmds: &[Cmd]) -> anyhow::Result<Vec<u8>> {
    pes_from_stream(&d.name, cmds, &threads(d))
}

pub fn write_pec_file(d: &Design) -> Vec<u8> {
    write_pec_file_with(d, &ExportOptions::default())
}

pub fn write_pec_file_with(d: &Design, opt: &ExportOptions) -> Vec<u8> {
    pec_file_from_stream(d, &stream_with(d, opt))
}

pub(super) fn pec_file_from_stream(d: &Design, cmds: &[Cmd]) -> Vec<u8> {
    let mut f = b"#PEC0001".to_vec();
    write_pec(&mut f, &d.name, cmds, &threads(d));
    f
}

/// What a color block is written as: a thread, or one of the entries at
/// the end of Brother's palette that aren't threads but an appliqué's steps
/// (the machine names the step, and a ScanNCut cuts by them).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Thread {
    Color([u8; 3]),
    /// 62: Appliqué Material, the outline to cut the piece out by.
    Material,
    /// 63: Appliqué Position, the placement line.
    Position,
    /// 64: Appliqué, the tack-down.
    TackDown,
}

/// 62, 63 and 64: no
/// ordinary thread is written as one, however near its color.
pub(super) const APPLIQUE_CODES: std::ops::RangeInclusive<usize> = 62..=64;

impl Thread {
    fn code(self, chart: &[Option<[u8; 3]>]) -> Option<usize> {
        match self {
            Thread::Color(c) => nearest_index(c, chart),
            Thread::Material => Some(62),
            Thread::Position => Some(63),
            Thread::TackDown => Some(64),
        }
    }
}

/// (The cover is what's seen when it's done, so it keeps its thread.)
fn threads(d: &Design) -> Vec<Thread> {
    d.blocks
        .iter()
        .enumerate()
        .map(|(i, b)| match d.applique_steps.get(&i) {
            Some(AppliqueStep::Material) => Thread::Material,
            Some(AppliqueStep::Placement) => Thread::Position,
            Some(AppliqueStep::TackDown) => Thread::TackDown,
            Some(AppliqueStep::Cover) | None => Thread::Color(b.color),
        })
        .collect()
}

/// The step a thread code says a block is (see [`Thread`]).
pub(super) fn applique_step(code: u8) -> Option<AppliqueStep> {
    match code {
        62 => Some(AppliqueStep::Material),
        63 => Some(AppliqueStep::Placement),
        64 => Some(AppliqueStep::TackDown),
        _ => None,
    }
}

/// The palette's threads, by code.
fn thread_chart() -> Vec<Option<[u8; 3]>> {
    let mut chart = pec_palette();
    chart[APPLIQUE_CODES].fill(None);
    chart
}

fn i16le(f: &mut Vec<u8>, v: i64) {
    f.extend_from_slice(&(v as i16 as u16).to_le_bytes());
}
fn u24le(f: &mut Vec<u8>, v: usize) {
    f.extend_from_slice(&(v as u32).to_le_bytes()[..3]);
}
fn f32le(f: &mut Vec<u8>, v: f64) {
    f.extend_from_slice(&(v as f32).to_le_bytes());
}

/// Each jump or stitch section takes one entry in the PES object. The
/// embedded PEC stitch stream has no such limit.
#[derive(Debug)]
pub(super) struct TooManySections;

impl std::fmt::Display for TooManySections {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("This design exceeds the PES limit of 65,535 jump and stitch sections. Export as PEC or split the design.")
    }
}

impl std::error::Error for TooManySections {}

pub fn pes_from_stream(name: &str, cmds: &[Cmd], threads: &[Thread]) -> anyhow::Result<Vec<u8>> {
    super::check_colors("pes", threads.len())?;
    let mut f: Vec<u8> = Vec::with_capacity(cmds.len() * 6 + 4096);
    f.extend_from_slice(b"#PES0001");
    let b = stream_bounds(cmds);
    let (cx, cy) = ((b.max.x + b.min.x) / 2.0, (b.max.y + b.min.y) / 2.0);
    let (left, top, right, bottom) = (b.min.x - cx, b.min.y - cy, b.max.x - cx, b.max.y - cy);

    let pec_ptr = f.len();
    f.extend_from_slice(&[0; 4]);
    let has_stitches = !cmds.is_empty();
    // Header v1: scale-to-fit, hoop 130x180, number of distinct block objects.
    i16le(&mut f, 1);
    i16le(&mut f, 1);
    i16le(&mut f, has_stitches as i64);
    if has_stitches {
        i16le(&mut f, 0xFFFF);
        i16le(&mut f, 0);
        write_pes_blocks(&mut f, cmds, threads, left, top, right, bottom, cx, cy)?;
    } else {
        i16le(&mut f, 0);
        i16le(&mut f, 0);
    }
    let pos = f.len() as u32;
    f[pec_ptr..pec_ptr + 4].copy_from_slice(&pos.to_le_bytes());
    write_pec_bounded(&mut f, name, cmds, threads, b);
    Ok(f)
}

fn write_pes_string_16(f: &mut Vec<u8>, s: &str) {
    i16le(f, s.len() as i64);
    f.extend_from_slice(s.as_bytes());
}

#[allow(clippy::too_many_arguments)]
fn write_pes_blocks(
    f: &mut Vec<u8>,
    cmds: &[Cmd],
    threads: &[Thread],
    left: f64,
    top: f64,
    right: f64,
    bottom: f64,
    cx: f64,
    cy: f64,
) -> Result<(), TooManySections> {
    write_pes_string_16(f, "CEmbOne");
    // CSewSeg header.
    let (width, height) = (right - left, bottom - top);
    let (hoop_w, hoop_h) = (1300.0, 1800.0);
    for _ in 0..8 {
        i16le(f, 0);
    }
    let trans_x = 350.0 + hoop_w / 2.0 - width / 2.0;
    let trans_y = 100.0 + height + hoop_h / 2.0 - height / 2.0;
    for v in [1.0, 0.0, 0.0, 1.0, trans_x, trans_y] {
        f32le(f, v);
    }
    i16le(f, 1);
    i16le(f, 0);
    i16le(f, 0);
    i16le(f, width as i64);
    i16le(f, height as i64);
    f.extend_from_slice(&[0; 8]);
    let sections_ptr = f.len();
    i16le(f, 0);
    i16le(f, 0xFFFF);
    i16le(f, 0); // more blocks follow

    write_pes_string_16(f, "CSewSeg");
    let chart = thread_chart();
    let (adjust_x, adjust_y) = (left + cx, bottom + cy);
    let mut color_index = 0usize;
    let thread = |i: usize| threads.get(i).copied().unwrap_or(Thread::Color([0, 0, 0]));
    let mut color_code = thread(color_index).code(&chart).unwrap_or(1);
    color_index += 1;
    let (mut sx, mut sy) = (0.0, 0.0);
    let mut section = 0u16;
    let mut colorlog = Vec::new();
    let mut prev_code: Option<usize> = None;
    for block in command_blocks(cmds) {
        let jump = match block[0].op {
            Op::Jump => true,
            Op::Stitch => false,
            Op::ColorChange => {
                color_code = thread(color_index).code(&chart).unwrap_or(1);
                color_index += 1;
                continue;
            }
            _ => continue,
        };
        if section != 0 {
            i16le(f, 0x8003); // section end
        }
        if prev_code != Some(color_code) {
            colorlog.push((section, color_code));
            prev_code = Some(color_code);
        }
        i16le(f, i64::from(jump));
        i16le(f, color_code as i64);
        i16le(f, if jump { 2 } else { block.len() as i64 });
        // Write directly from the section. Jumps start at the last
        // needle point and do not update it.
        let mut point = |x: f64, y: f64| {
            i16le(f, (x - adjust_x) as i64);
            i16le(f, (y - adjust_y) as i64);
        };
        let last = block.last().unwrap();
        if jump {
            point(sx, sy);
            point(last.x, last.y);
        } else {
            for c in block {
                point(c.x, c.y);
            }
            (sx, sy) = (last.x, last.y);
        }
        section = section.checked_add(1).ok_or(TooManySections)?;
    }
    i16le(f, colorlog.len() as i64);
    for (s, c) in &colorlog {
        i16le(f, i64::from(*s));
        i16le(f, *c as i64);
    }
    f[sections_ptr..sections_ptr + 2].copy_from_slice(&section.to_le_bytes());
    i16le(f, 0);
    i16le(f, 0); // no more blocks
    Ok(())
}

/// For a standalone bundle listing. During export the writer checks the
/// count as it goes, so it never has to build the command stream twice.
pub(super) fn sections_fit(d: &Design) -> bool {
    command_blocks(&stream(d))
        .filter(|block| matches!(block[0].op, Op::Stitch | Op::Jump))
        .nth(u16::MAX as usize)
        .is_none()
}

/// CSewSeg has a 16-bit point count per section. Split long sequences
/// of needle points without inserting a jump or a thread change. Jump
/// sections only store their endpoints, regardless of the number of moves.
fn command_blocks(cmds: &[Cmd]) -> impl Iterator<Item = &[Cmd]> {
    cmds.chunk_by(|a, b| a.op == b.op).flat_map(|block| {
        let max = if block[0].op == Op::Stitch { u16::MAX as usize } else { block.len() };
        block.chunks(max)
    })
}

pub fn write_pec(f: &mut Vec<u8>, name: &str, cmds: &[Cmd], threads: &[Thread]) {
    write_pec_bounded(f, name, cmds, threads, stream_bounds(cmds));
}

fn write_pec_bounded(f: &mut Vec<u8>, name: &str, cmds: &[Cmd], threads: &[Thread], b: Bounds) {
    // Header.
    let short: String = name.chars().filter(|c| c.is_ascii()).take(8).collect();
    f.extend_from_slice(format!("LA:{short:<16}\r").as_bytes());
    f.extend_from_slice(&[0x20; 12]);
    f.extend_from_slice(&[0xFF, 0x00, 6, 38]);
    let indices = unique_palette(threads);
    if !indices.is_empty() {
        f.extend_from_slice(&[0x20; 12]);
        f.push((indices.len() - 1) as u8);
        f.extend(indices.iter().map(|&i| i as u8));
    } else {
        f.extend_from_slice(b"\x20\x20\x20\x20\x64\x20\x00\x20\x00\x20\x20\x20\xFF");
    }
    for _ in indices.len()..463 {
        f.push(0x20);
    }

    // Stitch block.
    let start = f.len();
    f.extend_from_slice(&[0, 0]);
    u24le(f, 0);
    f.extend_from_slice(&[0x31, 0xFF, 0xF0]);
    i16le(f, b.width().round() as i64);
    i16le(f, b.height().round() as i64);
    i16le(f, 0x1E0);
    i16le(f, 0x1B0);
    // Design box offset: where the box's top-left corner sits relative to
    // the stitch origin, as `0x9000 | -left` and `0x9000 | -top`. Brother
    // machines read these two words before the stitches. Without them they
    // take the first move for the box position and sew only the stitches
    // right of and below the stitch origin: the bottom-right quarter of a
    // centered design.
    let (left, top) = (b.min.x.round() as i64, b.min.y.round() as i64);
    pec_value(f, -left, true, 0x10);
    pec_value(f, -top, true, 0x10);
    pec_encode(f, cmds);
    let len = f.len() - start;
    f[start + 2..start + 5].copy_from_slice(&(len as u32).to_le_bytes()[..3]);

    // Thumbnails: the whole design, then one per color.
    let mut icon = PEC_ICON_BLANK;
    draw_scaled(
        &b,
        cmds.iter().filter(|c| c.op == Op::Stitch),
        &mut icon,
        4.0,
    );
    f.extend_from_slice(&icon);
    for block in color_blocks(cmds) {
        let mut icon = PEC_ICON_BLANK;
        draw_scaled(
            &b,
            block.iter().filter(|c| c.op == Op::Stitch),
            &mut icon,
            5.0,
        );
        f.extend_from_slice(&icon);
    }
}

fn color_blocks(cmds: &[Cmd]) -> Vec<&[Cmd]> {
    let mut out = Vec::new();
    let mut start = 0;
    for (i, c) in cmds.iter().enumerate() {
        if c.op == Op::ColorChange {
            out.push(&cmds[start..i]);
            start = i + 1;
        }
    }
    out.push(&cmds[start..]);
    out
}

/// Assign each distinct thread color its own PEC palette slot (no reuse),
/// then map every thread to its slot. Mirrors pyembroidery's `build_unique_palette`.
fn unique_palette(threads: &[Thread]) -> Vec<usize> {
    let mut palette = thread_chart();
    let mut chart: Vec<Option<[u8; 3]>> = vec![None; palette.len()];
    let mut seen: Vec<[u8; 3]> = Vec::new();
    for &t in threads {
        let Thread::Color(t) = t else {
            continue;
        };
        if seen.contains(&t) {
            continue;
        }
        seen.push(t);
        let Some(i) = nearest_index(t, &palette) else {
            break;
        };
        palette[i] = None;
        chart[i] = Some(t);
    }
    threads
        .iter()
        .map(|t| t.code(&chart).unwrap_or(0))
        .collect()
}

fn draw_scaled<'a>(
    b: &Bounds,
    pts: impl Iterator<Item = &'a Cmd>,
    icon: &mut [u8; 228],
    buffer: f64,
) {
    let (w, h) = (b.width().max(1.0), b.height().max(1.0));
    let scale = ((48.0 - buffer) / w).min((38.0 - buffer) / h);
    let c = b.center();
    let (tx, ty) = (-c.x * scale + 24.0, -c.y * scale + 19.0);
    for p in pts {
        let x = (p.x * scale + tx).floor() as i64;
        let y = (p.y * scale + ty).floor() as i64;
        if (0..48).contains(&x) && (0..38).contains(&y) {
            icon[(y * 6 + x / 8) as usize] |= 1 << (x % 8);
        }
    }
}

fn pec_value(f: &mut Vec<u8>, v: i64, long: bool, flag: u16) {
    if !long && -64 < v && v < 63 {
        f.push((v & 0x7F) as u8);
    } else {
        let mut x = (v as u16) & 0x0FFF;
        x |= 0x8000;
        x |= flag << 8;
        f.extend_from_slice(&x.to_be_bytes());
    }
}

/// PEC stitch encoding (pyembroidery `pec_encode`).
fn pec_encode(f: &mut Vec<u8>, cmds: &[Cmd]) {
    const JUMP_CODE: u16 = 0x10;
    const TRIM_CODE: u16 = 0x20;
    let mut color_two = true;
    let mut jumping = true;
    let mut init = true;
    // The thread's been cut since the last stitch: the move that follows
    // is a trim's. (One that's not, an object's `join=jump`, is a plain
    // jump: the thread's carried, for snipping by hand.)
    let mut cut = false;
    let (mut xx, mut yy) = (0i64, 0i64);
    for c in cmds {
        let dx = c.x.round() as i64 - xx;
        let dy = c.y.round() as i64 - yy;
        xx += dx;
        yy += dy;
        match c.op {
            Op::Stitch => {
                if jumping {
                    if dx != 0 && dy != 0 {
                        pec_value(f, 0, false, 0);
                        pec_value(f, 0, false, 0);
                    }
                    jumping = false;
                }
                cut = false;
                pec_value(f, dx, false, 0);
                pec_value(f, dy, false, 0);
            }
            Op::Jump => {
                jumping = true;
                let flag = if init || !cut { JUMP_CODE } else { TRIM_CODE };
                pec_value(f, dx, true, flag);
                pec_value(f, dy, true, flag);
            }
            Op::ColorChange => {
                if jumping {
                    pec_value(f, 0, false, 0);
                    pec_value(f, 0, false, 0);
                    jumping = false;
                }
                f.extend_from_slice(&[0xFE, 0xB0, if color_two { 2 } else { 1 }]);
                color_two = !color_two;
            }
            Op::Trim => cut = true,
            Op::End => {
                f.push(0xFF);
                break;
            }
        }
        init = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_section_count_must_fit_even_when_every_section_is_short() {
        let point = Cmd { x: 1.0, y: 2.0, op: Op::Stitch };
        let mut cmds: Vec<_> = std::iter::repeat_n([point, Cmd { op: Op::Jump, ..point }], 32_768)
            .flatten()
            .collect();
        let last = cmds.pop().unwrap();
        let bytes = pes_from_stream("limit", &cmds, &[Thread::Color([0; 3])]).unwrap();
        let seg = bytes.windows(7).position(|b| b == b"CSewSeg").unwrap();
        assert_eq!(&bytes[seg - 8..seg - 6], &u16::MAX.to_le_bytes());
        cmds.push(last);
        let err = pes_from_stream("over", &cmds, &[Thread::Color([0; 3])]).unwrap_err();
        assert!(err.is::<TooManySections>());
    }

    #[test]
    fn long_stitch_sections_keep_every_point_and_the_next_color() {
        let point = Cmd { x: 1.0, y: 2.0, op: Op::Stitch };
        let mut cmds = vec![point; 65_536];
        cmds.push(Cmd { op: Op::ColorChange, ..point });
        cmds.push(point);
        let bytes = pes_from_stream("long", &cmds, &[Thread::Color([0; 3]), Thread::Color([255; 3])]).unwrap();
        let seg = bytes.windows(7).position(|b| b == b"CSewSeg").unwrap();
        let word = |i| u16::from_le_bytes([bytes[i], bytes[i + 1]]);
        assert_eq!(word(seg - 8), 3);
        let mut at = seg + 7;
        for (i, len) in [65_535, 1, 1].into_iter().enumerate() {
            if i > 0 {
                assert_eq!(word(at), 0x8003);
                at += 2;
            }
            assert_eq!(word(at), 0);
            assert_eq!(word(at + 4) as usize, len);
            at += 6 + 4 * len;
        }
        assert_eq!(word(at), 2);
        assert_eq!(word(at + 6), 2, "second color starts in section 2");
    }

    /// The thread codes in a PEC block's header.
    fn codes(pec: &[u8]) -> Vec<u8> {
        let at = pec.windows(3).position(|b| b == b"LA:").unwrap() + 48;
        pec[at + 1..at + 2 + pec[at] as usize].to_vec()
    }

    fn sewn(svg: &str) -> Design {
        let svg = format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="80mm" height="40mm" viewBox="0 0 80 40">{svg}</svg>"##);
        crate::document::Document::from_svg(&svg, "codes", None).unwrap().plan()
    }

    /// A PES's appliqué codes are kept when it's opened or placed and saved
    /// again, until the object is given another thread.
    #[test]
    fn a_files_applique_steps_are_kept_until_its_recolored() {
        use crate::document::{Document, Placement};
        let d = sewn(r##"<rect id="applique" x="5" y="5" width="30" height="30" fill="#ed171f"/>
            <rect id="applique_2" x="42" y="5" width="30" height="30" fill="#0a55a3"/>"##);
        let red = nearest_index([0xed, 0x17, 0x1f], &thread_chart()).unwrap() as u8;
        let was = codes(&write_pes(&d).unwrap());
        assert_eq!(was.iter().filter(|c| **c == 63).count(), 2, "{was:?}");
        // With the outline to cut by, which other programs' files have.
        let mut cut = d.clone();
        cut.applique_steps.insert(0, AppliqueStep::Material);
        for (d, first) in [(&d, 63), (&cut, 62)] {
            for (ext, bytes) in [("pes", write_pes(d).unwrap()), ("pec", write_pec_file(d))] {
                let was = codes(&bytes);
                assert_eq!(was[0], first);
                let file = crate::formats::read::read_stitch_file(&bytes, ext).unwrap();
                assert!(file.opened && file.blocks[0].step.is_some());
                let svg = crate::formats::read::import_svg(&file, ext, None);
                let doc = Document::from_svg(&svg, "back", None).unwrap();
                let again = Document::from_svg(&doc.to_svg().unwrap(), "back", None).unwrap();
                assert_eq!(codes(&write_pes(&again.plan()).unwrap()), was, "{ext}");
                let (kept, opt) = crate::formats::plan::read(&crate::formats::plan::write(&doc.plan(), &doc.settings.export_options())).unwrap();
                assert_eq!(kept.applique_steps, doc.plan().applique_steps);
                assert_eq!(codes(&crate::formats::write_format_with(&kept, "pes", &opt).unwrap()), was);
                let mut host = Document::empty();
                host.place_stitch_file(&bytes, ext, "patch", Placement::default()).unwrap();
                assert_eq!(codes(&write_pes(&host.plan()).unwrap()), was, "placed {ext}");
                // Recolored, it's that thread; put back, the step again.
                let mut other = doc.clone();
                let theirs = other.shapes[0].color;
                for s in other.shapes.iter_mut().filter(|s| s.color == theirs) {
                    s.color = [0xed, 0x17, 0x1f];
                }
                let now = codes(&write_pes(&other.plan()).unwrap());
                assert!(now[0] == red && !now.contains(&first), "{now:?}");
                assert!(other.restore_original_colors() > 0);
                assert_eq!(codes(&write_pes(&other.plan()).unwrap()), was);
                // Checked and repaired, it says so too.
                let checked = crate::formats::repair::check(&bytes, ext).unwrap();
                assert_eq!(codes(&checked.write("pes").unwrap()), was);
            }
        }
    }

    /// One with its stitches edited says its steps only while it has them all:
    /// a satin cover is never written as one.
    #[test]
    fn an_edited_applique_without_a_step_has_no_marks() {
        use crate::edited::Stitches;
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="40mm" height="40mm" viewBox="0 0 40 40"><rect id="applique" x="5" y="5" width="30" height="30" fill="#ed171f"/></svg>"##;
        let doc = crate::document::Document::from_svg(svg, "a", None).unwrap();
        let red = nearest_index([0xed, 0x17, 0x1f], &thread_chart()).unwrap() as u8;
        let d = doc.plan();
        let stops = d.shape_stitch_stops(0);
        let (runs, layers): (Vec<_>, Vec<_>) = d.shape_stitches_marked(0).into_iter().unzip();
        for (gone, want) in [(None, vec![63, 64, red]), (Some(0), vec![red; 2]), (Some(1), vec![red; 2]), (Some(2), vec![red; 2])] {
            let mut left = runs.clone();
            if let Some(k) = gone {
                left[k].clear();
            }
            let mut e = doc.clone();
            e.shapes[0].stitches = Stitches::stepped_at_origin(&left, &layers, &stops, e.shapes[0].origin);
            assert_eq!(codes(&write_pes(&e.plan()).unwrap()), want, "{gone:?}");
        }
    }

    #[test]
    fn ordinary_threads_are_never_written_as_applique_steps() {
        // The very colors the palette gives the three codes.
        let d = sewn(r##"<rect x="2" y="5" width="20" height="20" fill="#ff9900"/>
            <rect x="28" y="5" width="20" height="20" fill="#fff08d"/>
            <rect x="54" y="5" width="20" height="20" fill="#ffc8c8"/>"##);
        assert_eq!(d.blocks.len(), 3);
        let mut got = codes(&write_pes(&d).unwrap());
        assert!(got.iter().all(|c| (1..62).contains(c)), "{got:?}");
        got.sort();
        got.dedup();
        assert_eq!(got.len(), 3, "each its own");
        // More colors than the palette has: still none of them.
        let many: Vec<_> = (0..100u8).map(|i| Thread::Color([255, 100 + i, i])).collect();
        assert!(unique_palette(&many).iter().all(|c| !APPLIQUE_CODES.contains(c)));
    }

    #[test]
    fn an_appliques_placement_and_tack_down_are_marked_and_its_cover_keeps_its_thread() {
        let whole = r##"<rect id="applique" x="5" y="5" width="30" height="30" fill="#ed171f"/>"##;
        let d = sewn(whole);
        let pes = write_pes(&d).unwrap();
        let red = nearest_index([0xed, 0x17, 0x1f], &thread_chart()).unwrap() as u8;
        assert_eq!(codes(&pes), [63, 64, red]);
        assert_eq!(codes(&write_pec_file(&d)), [63, 64, red]);
        // One with no tack-down has a placement line and a cover, which
        // keeps its thread and isn't said to be a tack-down.
        for (said, steps) in [
            ("cover=e", 2),
            ("cover=v", 2),
            ("tack=off", 2),
            ("tack=run", 3),
            ("tack=e", 3),
        ] {
            let d = sewn(&whole.replace("applique", &format!("applique {said}")));
            let marks: &[u8] = if steps == 2 { &[63, red] } else { &[63, 64, red] };
            assert_eq!(codes(&write_pes(&d).unwrap()), marks, "{said}");
            assert_eq!(d.applique_steps.len(), steps, "{said}");
            assert_eq!(d.applique_steps[&(steps - 1)], AppliqueStep::Cover, "{said}");
        }
        // Broken apart, each object is its own step.
        let apart: String = ["placement", "tackdown", "cover"]
            .map(|s| format!(r##"<rect id="applique step={s} stop=1" x="5" y="5" width="30" height="30" fill="#ed171f"/>"##))
            .concat();
        assert_eq!(codes(&write_pes(&sewn(&apart)).unwrap()), [63, 64, red]);
        // A placement line in one block with other sewing isn't one.
        let before = r##"<rect x="45" y="5" width="20" height="20" fill="#ed171f"/>"##;
        let d = sewn(&format!("{before}{whole}"));
        assert_eq!(codes(&write_pes(&d).unwrap()), [red, 64, red]);
    }
}

//! Embrilliance's BX fonts: keyboard fonts of letters already digitized,
//! typed as lettering whose letters are those stitches (see [`lay_out`]).
//!
//! This reads the stitch-based kind, an alphabet of machine files (one
//! letter each, a PES usually) mapped to the keys they're typed with. The
//! other kind, made in Embrilliance's own digitizer from shapes and
//! settings, isn't read.
//!
//! The file, as found in fonts whose licence lets them be read:
//!
//! - `BX001`, then what the installer says and shows: the font's name
//!   (`installName`), its copyright (`(c)`) and how it may be used
//!   (`usage`), each a name, then its length (u32) and text.
//! - `BRITONLEAPDIG003`, a byte, the size (u32) of what follows unpacked,
//!   and that, in bzip2 without its four-byte `BZh` header.
//! - Unpacked: how many letters (u32), then each letter's stitches and
//!   records about it.
//!   - Stitches: `2`, `2`, `n` (u32 each), `n` u32 (0 in every font seen),
//!     `n` u32 flags (bit 1, value 2: the needle gets there by a jump), `n`
//!     i16 steps across, then `n` i16 steps up, in 0.025 mm, from the
//!     middle of the letter.
//!   - Records: `IDMDTL`, how many entries (u32), and each entry: the
//!     length of its name (u32), the name (or, named before, a u16 number
//!     for it), the length of its value (u32) and the value. Some records
//!     have more after their entries.
//!   - The `Expanded` record's more is the letter's baseline, a line from
//!     its left: from two bytes on, i32s in 16.16; the 14th is where it
//!     starts across, the 17th how high it is (from the middle, up).
//!   - The `treeitem` record has the letter's `index`, its file's name,
//!     and in the entry after the name, the key it's typed with (a capital
//!     is written with a `U` after it: `AU`).

use crate::geom::{P, Polyline};
use anyhow::{Context, Result, bail};
use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock, RwLock};

/// A BX font's unit: 0.025 mm.
pub const UNIT_MM: f64 = 0.025;

/// The most letters a font is read with, needle points a letter is, and
/// bytes it unpacks to: far past any real one.
const MAX_LETTERS: usize = 10_000;
const MAX_POINTS: usize = 1_000_000;
const MAX_UNPACKED: usize = 256 << 20;

/// Why the kind of BX font made of shapes isn't read (see [`is_native`]).
#[derive(Debug)]
struct Native(&'static str);

impl std::fmt::Display for Native {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} (a native BX font, made of shapes, can't be read)", self.0)
    }
}

impl std::error::Error for Native {}

/// Whether a BX font couldn't be read because it's a native one, made of
/// shapes, not a damaged file.
pub fn is_native(e: &anyhow::Error) -> bool {
    e.downcast_ref::<Native>().is_some()
}

/// One letter: its stitches, where its baseline is and how wide it is.
#[derive(Clone, Debug)]
pub struct Glyph {
    /// Runs of needle points (each run begins where the needle jumped to),
    /// in font units from the letter's middle, y up.
    pub runs: Vec<Vec<(i32, i32)>>,
    /// Its left and right edges (font units).
    pub left: f64,
    pub right: f64,
    /// How high its baseline is (font units, up from its middle).
    pub baseline: f64,
    /// Its top and bottom (font units).
    pub top: f64,
    pub bottom: f64,
    /// Lazily traced closed rings round what its stitches cover (see [`Self::outline`]).
    outline: OnceLock<Vec<Vec<(f64, f64)>>>,
}

impl PartialEq for Glyph {
    fn eq(&self, other: &Self) -> bool {
        self.runs == other.runs
            && self.left == other.left
            && self.right == other.right
            && self.baseline == other.baseline
            && self.top == other.top
            && self.bottom == other.bottom
    }
}

impl Glyph {
    pub fn width(&self) -> f64 {
        self.right - self.left
    }

    /// Where it's stitched: closed rings round what its stitches cover,
    /// holes wound the other way (font units, as `runs`). What it's sewn
    /// over is cut away inside these, as under any object. Computed lazily
    /// on first use so opening a font doesn't trace every unused glyph.
    pub fn outline(&self) -> &[Vec<(f64, f64)>] {
        self.outline.get_or_init(|| stitched_outline(&self.runs))
    }
}

/// A stitch-based BX font.
#[derive(Clone, Debug)]
pub struct BxFont {
    /// What it's called: the name it installs as.
    pub name: String,
    pub copyright: Option<String>,
    /// How it may be used, as its maker says it.
    pub usage: Option<String>,
    /// Each key's letter.
    pub glyphs: BTreeMap<char, Glyph>,
    /// How tall its capitals are above the baseline (font units): what its
    /// size is measured by.
    pub cap: f64,
}

impl BxFont {
    /// Read a BX file.
    pub fn parse(data: &[u8], fallback_name: &str) -> Result<BxFont> {
        if !data.starts_with(b"BX001") {
            bail!("not a BX font");
        }
        let text = |name: &[u8]| outer_text(data, name);
        let name = text(b"installName")
            .map(|n| plain_name(&n))
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| plain_name(fallback_name));
        let unpacked = unpack(data)?;
        let mut glyphs = read_letters(&unpacked)?;
        if glyphs.is_empty() {
            bail!(Native("no letters"));
        }
        let cap = cap_height(&glyphs);
        // (Nothing to measure a size by: not a font to type with.)
        if cap <= 0.0 {
            glyphs.clear();
            bail!("its letters have no height");
        }
        Ok(BxFont {
            name,
            copyright: text(b"(c)"),
            usage: text(b"usage"),
            glyphs,
            cap,
        })
    }

    pub fn open(path: &std::path::Path) -> Result<BxFont> {
        let data = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
        let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        BxFont::parse(&data, &stem).with_context(|| format!("reading {}", path.display()))
    }

    /// The letter typed with `c`: its own, else the other case's (a font
    /// of capitals typed in small letters).
    pub fn glyph(&self, c: char) -> Option<&Glyph> {
        self.glyphs.get(&c).or_else(|| {
            let other: Vec<char> = if c.is_lowercase() {
                c.to_uppercase().collect()
            } else {
                c.to_lowercase().collect()
            };
            (other.len() == 1).then(|| self.glyphs.get(&other[0])).flatten()
        })
    }

    /// Whether `c` is typed with it: one of its letters, or a space.
    pub fn has(&self, c: char) -> bool {
        is_space(c) || self.glyph(c).is_some()
    }
}

/// Laid out as a space: a space, a tab (as lettering lays one out).
fn is_space(c: char) -> bool {
    c.is_whitespace()
}

/// A name without the copy number a download gave it: `Font (1)`.
fn plain_name(n: &str) -> String {
    let n = n.trim();
    if let Some(open) = n.rfind(" (")
        && n.ends_with(')')
        && n[open + 2..n.len() - 1].chars().all(|c| c.is_ascii_digit())
        && open + 3 < n.len()
    {
        return n[..open].trim().to_string();
    }
    n.to_string()
}

fn u32_at(d: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(d.get(at..at + 4)?.try_into().ok()?))
}

fn i32_at(d: &[u8], at: usize) -> Option<i32> {
    Some(i32::from_le_bytes(d.get(at..at + 4)?.try_into().ok()?))
}

fn find(d: &[u8], what: &[u8], from: usize) -> Option<usize> {
    if from >= d.len() || what.is_empty() {
        return None;
    }
    d[from..].windows(what.len()).position(|w| w == what).map(|k| k + from)
}

/// Decode a NUL-terminated BX text field: UTF-8 when valid, otherwise
/// Windows-1252 (the encoding used by many legacy BX fonts for accented keys
/// and copyright notices).
fn decode_text(raw: &[u8]) -> String {
    // (No control character is kept: a font's name is written into the
    // design's file, where one can't be read back.)
    if let Ok(s) = std::str::from_utf8(raw) {
        return s.chars().filter(|c| !c.is_control()).collect();
    }
    const CP1252: [char; 32] = [
        '\u{20AC}', '\u{0081}', '\u{201A}', '\u{0192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}',
        '\u{02C6}', '\u{2030}', '\u{0160}', '\u{2039}', '\u{0152}', '\u{008D}', '\u{017D}', '\u{008F}',
        '\u{0090}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}',
        '\u{02DC}', '\u{2122}', '\u{0161}', '\u{203A}', '\u{0153}', '\u{009D}', '\u{017E}', '\u{0178}',
    ];
    raw.iter()
        .map(|&b| {
            if (0x80..=0x9F).contains(&b) {
                CP1252[(b - 0x80) as usize]
            } else {
                b as char
            }
        })
        .filter(|c| !c.is_control())
        .collect()
}

/// A text the installer has: after its name (with its NUL), its length and
/// the text (with its NUL), scanned in the header before the packed payload.
fn outer_text(d: &[u8], name: &[u8]) -> Option<String> {
    let header = match find(d, b"BRITONLEAPDIG003", 0) {
        Some(end) => &d[..end],
        None => d,
    };
    let mut key = name.to_vec();
    key.push(0);
    let at = find(header, &key, 0)?.checked_add(key.len())?;
    let len = u32_at(header, at)? as usize;
    let start = at.checked_add(4)?;
    let end = start.checked_add(len.min(4096))?;
    let raw = header.get(start..end)?;
    let raw = raw.split(|&b| b == 0).next()?;
    let s = decode_text(raw).trim().to_string();
    (!s.is_empty()).then_some(s)
}

/// The letters' stitches and records, unpacked.
fn unpack(d: &[u8]) -> Result<Vec<u8>> {
    use std::io::Read;
    const MARK: &[u8] = b"BRITONLEAPDIG003";
    const BLOCK: &[u8] = b"1AY&SY";
    let mut from = 0;
    while let Some(at) = find(d, MARK, from) {
        from = at + MARK.len();
        // (Its NUL, the unpacked size, then bzip2's first block.)
        let Some(start) = from.checked_add(5) else {
            break;
        };
        if d.get(start..start + BLOCK.len()) != Some(BLOCK) {
            continue;
        }
        // Cap initial capacity from the untrusted header size so a tiny
        // malformed file cannot force a 256 MiB allocation up front.
        let hinted = u32_at(d, from + 1).unwrap_or(0) as usize;
        let cap = hinted.min(d.len().saturating_mul(8)).min(4 << 20);
        // (Any block size fits the largest, 900 kB: `BZh9`.)
        let stream = (&b"BZh9"[..]).chain(&d[start..]);
        let mut out = Vec::with_capacity(cap);
        bzip2::read::BzDecoder::new(stream)
            .take(MAX_UNPACKED as u64 + 1)
            .read_to_end(&mut out)
            .context("unpacking its letters")?;
        if out.len() > MAX_UNPACKED {
            bail!("its unpacked letters exceed the size limit");
        }
        return Ok(out);
    }
    bail!(Native("its letters aren't there"))
}

const JUMP: u32 = 2;
/// The flags a needle point has been seen with.
const FLAGS: [u32; 6] = [0, JUMP, 0x1_0000, 0x1_0002, 0x2_0000, 0x2_0002];
const MAX_COORD: i64 = 10_000_000;

/// A letter's stitches at `at`: the runs, and where they end. None where
/// there aren't any.
fn stitches_at(d: &[u8], at: usize) -> Option<(Vec<Vec<(i32, i32)>>, usize)> {
    if u32_at(d, at)? != 2 || u32_at(d, at.checked_add(4)?)? != 2 {
        return None;
    }
    let n = u32_at(d, at.checked_add(8)?)? as usize;
    if n == 0 || n > MAX_POINTS {
        return None;
    }
    let flags = at.checked_add(12)?.checked_add(4usize.checked_mul(n)?)?;
    let xs = flags.checked_add(4usize.checked_mul(n)?)?;
    let ys = xs.checked_add(2usize.checked_mul(n)?)?;
    let end = ys.checked_add(2usize.checked_mul(n)?)?;
    if end > d.len() {
        return None;
    }
    let flag = |k: usize| u32_at(d, flags + 4 * k).unwrap_or(u32::MAX);
    // (The first point is where the needle jumps to.)
    if flag(0) & JUMP == 0 || !(0..n).all(|k| FLAGS.contains(&flag(k))) {
        return None;
    }
    let step = |base: usize, k: usize| i16::from_le_bytes([d[base + 2 * k], d[base + 2 * k + 1]]) as i64;
    let (mut x, mut y) = (0i64, 0i64);
    let mut runs: Vec<Vec<(i32, i32)>> = Vec::new();
    for k in 0..n {
        x += step(xs, k);
        y += step(ys, k);
        if x.abs() > MAX_COORD || y.abs() > MAX_COORD {
            return None;
        }
        let pt = (x as i32, y as i32);
        if flag(k) & JUMP != 0 || runs.is_empty() {
            runs.push(Vec::new());
        }
        let run = runs.last_mut()?;
        if run.last() != Some(&pt) {
            run.push(pt);
        }
    }
    runs.retain(|r| r.len() >= 2);
    Some((runs, end))
}

/// The next letter's stitches from `from`.
fn next_stitches(d: &[u8], mut from: usize) -> Option<(usize, Vec<Vec<(i32, i32)>>, usize)> {
    const HEAD: &[u8] = &[2, 0, 0, 0, 2, 0, 0, 0];
    while let Some(at) = find(d, HEAD, from) {
        if let Some((runs, end)) = stitches_at(d, at) {
            return Some((at, runs, end));
        }
        from = at + 1;
    }
    None
}

/// A record's entries' end (its more, if it has any, is from there).
fn record_end(d: &[u8], at: usize) -> Option<usize> {
    if d.get(at..at.checked_add(6)?)? != b"IDMDTL" {
        return None;
    }
    let n = u32_at(d, at + 6)? as usize;
    if n > 10_000 {
        return None;
    }
    let mut q = at.checked_add(10)?;
    for _ in 0..n {
        q = entry(d, q)?.2;
    }
    Some(q)
}

/// The entry at `at`: its name (None where it's a number for one named
/// before), its value, and where it ends.
fn entry(d: &[u8], at: usize) -> Option<(Option<&[u8]>, &[u8], usize)> {
    let len = u32_at(d, at)? as usize;
    let name_start = at.checked_add(4)?;
    let named = name_start
        .checked_add(len)
        .and_then(|end| d.get(name_start..end).map(|name| (name, end)))
        .filter(|(name, _)| {
            len >= 2
                && name[len - 1] == 0
                && name[..len - 1].iter().all(|c| (32..127).contains(c))
        });
    let (name, q) = match named {
        Some((name, end)) => (Some(&name[..len - 1]), end),
        None => (None, at.checked_add(6)?),
    };
    let vlen = u32_at(d, q)? as usize;
    let val_start = q.checked_add(4)?;
    let val_end = val_start.checked_add(vlen)?;
    let value = d.get(val_start..val_end)?;
    Some((name, value, val_end))
}

/// The record before `at` (the one an entry named at `at` is in).
fn record_before(d: &[u8], at: usize) -> Option<usize> {
    d[..at].windows(6).rposition(|w| w == b"IDMDTL")
}

/// What's known of a letter from its records (`d` from its stitches' end
/// to the next letter's): its index, key and how high its baseline is.
/// (Where the baseline starts across is where its stitches start: the
/// letter's left is taken from them.)
fn letter_records(d: &[u8]) -> Option<(usize, char, f64)> {
    let fixed = |v: i32| v as f64 / 65536.0;
    let expanded = find(d, b"Expanded\0", 0)?;
    let end = record_end(d, record_before(d, expanded)?)?;
    let baseline = fixed(i32_at(d, end + 2 + 16 * 4)?);
    let item = find(d, b"treeitem\0", 0)?;
    let index_at = find(d, b"index\0", item)?;
    let index = u32_at(d, index_at + 10)? as usize;
    // Its file's name ends `\t`; the key is in the next entry.
    let named = find(d, b"\t\t\t", item)?;
    let after = d[named + 3..].iter().position(|&b| b == b'\t')? + named + 3;
    let key_at = after + 2;
    let (_, value, _) = entry(d, key_at)?;
    let key = decode_text(value.split(|&b| b == 0).next()?);
    let mut chars = key.chars();
    let first = chars.next()?;
    Some((index, first, baseline))
}

fn read_letters(d: &[u8]) -> Result<BTreeMap<char, Glyph>> {
    let count = u32_at(d, 0).context("empty")? as usize;
    if count == 0 || count > MAX_LETTERS {
        bail!("{count} letters");
    }
    let mut found: Vec<(Vec<Vec<(i32, i32)>>, usize, usize)> = Vec::new();
    let mut from = 4;
    while found.len() < count {
        let Some((at, runs, end)) = next_stitches(d, from) else {
            break;
        };
        if let Some(last) = found.last_mut() {
            last.2 = at;
        }
        found.push((runs, end, d.len()));
        from = end;
    }
    let mut by_index: Vec<(usize, char, Glyph)> = Vec::new();
    for (runs, start, end) in found {
        let Some((index, key, baseline)) = letter_records(&d[start..end]) else {
            continue;
        };
        let pts = runs.iter().flatten();
        let (mut lo, mut hi) = ((i32::MAX, i32::MAX), (i32::MIN, i32::MIN));
        for &(x, y) in pts {
            lo = (lo.0.min(x), lo.1.min(y));
            hi = (hi.0.max(x), hi.1.max(y));
        }
        if lo.0 > hi.0 {
            continue;
        }
        by_index.push((
            index,
            key,
            Glyph {
                outline: OnceLock::new(),
                runs,
                left: lo.0 as f64,
                right: hi.0 as f64,
                baseline,
                top: hi.1 as f64,
                bottom: lo.1 as f64,
            },
        ));
    }
    by_index.sort_by_key(|(i, _, _)| *i);
    let mut glyphs = BTreeMap::new();
    for (_, key, g) in by_index {
        // (A key mapped twice: the first.)
        glyphs.entry(key).or_insert(g);
    }
    Ok(glyphs)
}

/// The grid a letter's outline is found on (font units: 0.25 mm).
const CELL: i32 = 10;
/// Longer than this (font units: 12 mm), a stitch is thread carried to
/// another part of the letter, not part of what it covers.
const LONGEST: f64 = 480.0;

/// Where a letter's stitches lie: they're drawn on a 0.25 mm grid, the
/// gaps between them closed (0.25 mm out and back in again), and the
/// cells they cover traced round (see [`Glyph::outline`]).
fn stitched_outline(runs: &[Vec<(i32, i32)>]) -> Vec<Vec<(f64, f64)>> {
    const GROW: i32 = 1;
    const SHRINK: i32 = 1;
    let pts = runs.iter().flatten();
    let (Some(x0), Some(y0)) = (pts.clone().map(|p| p.0).min(), pts.clone().map(|p| p.1).min()) else {
        return Vec::new();
    };
    let (x1, y1) = (pts.clone().map(|p| p.0).max().unwrap_or(x0), pts.map(|p| p.1).max().unwrap_or(y0));
    let pad = GROW + 2;
    let span = |lo: i32, hi: i32| -> Option<usize> {
        let cells = (hi as i64 - lo as i64) / CELL as i64 + 1 + 2 * pad as i64;
        usize::try_from(cells).ok()
    };
    let (Some(w), Some(h)) = (span(x0, x1), span(y0, y1)) else {
        return Vec::new();
    };
    // (A letter is centimetres at most: a grid of tens of thousands.)
    let Some(area) = w.checked_mul(h) else {
        return Vec::new();
    };
    if area > 4_000_000 {
        return Vec::new();
    }
    let cell = |x: f64, y: f64| -> (usize, usize) {
        (
            ((x - x0 as f64) / CELL as f64).floor().clamp(0.0, (w - 1 - pad as usize) as f64)
                as usize
                + pad as usize,
            ((y - y0 as f64) / CELL as f64).floor().clamp(0.0, (h - 1 - pad as usize) as f64)
                as usize
                + pad as usize,
        )
    };
    let mut on = vec![false; area];
    for run in runs {
        for pair in run.windows(2) {
            let (a, b) = ((pair[0].0 as f64, pair[0].1 as f64), (pair[1].0 as f64, pair[1].1 as f64));
            let len = (b.0 - a.0).hypot(b.1 - a.1);
            if len > LONGEST {
                continue;
            }
            let steps = (len / (CELL as f64 / 2.0)).ceil().max(1.0) as usize;
            for k in 0..=steps {
                let t = k as f64 / steps as f64;
                let (cx, cy) = cell(a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
                on[cy * w + cx] = true;
            }
        }
    }
    // Grown by a disc of `r` cells (`grow`), or shrunk by one (else).
    let spread = |on: &[bool], r: i32, grow: bool| -> Vec<bool> {
        let mut out = vec![!grow; w * h];
        for y in 0..h as i32 {
            for x in 0..w as i32 {
                let mut any = false;
                'look: for dy in -r..=r {
                    for dx in -r..=r {
                        if dx * dx + dy * dy > r * r {
                            continue;
                        }
                        let (nx, ny) = (x + dx, y + dy);
                        let v = nx >= 0
                            && ny >= 0
                            && (nx as usize) < w
                            && (ny as usize) < h
                            && on[ny as usize * w + nx as usize];
                        if v == grow {
                            any = true;
                            break 'look;
                        }
                    }
                }
                out[y as usize * w + x as usize] = if grow { any } else { !any };
            }
        }
        out
    };
    let closed = spread(&spread(&on, GROW, true), SHRINK, false);
    let at = |&(px, py): &(i32, i32)| {
        P::new(
            x0 as f64 + (px - pad) as f64 * CELL as f64,
            y0 as f64 + (py - pad) as f64 * CELL as f64,
        )
    };
    let mut rings: Vec<Polyline> = Vec::new();
    for c in vectorcraft_trace::trace_mask(&closed, w, h) {
        // (Specks: not worth a ring.)
        if c.pixels < 4 {
            continue;
        }
        rings.push(c.outer.pts.iter().map(at).collect());
        rings.extend(c.holes.iter().filter(|l| l.area2.abs() >= 8).map(|l| l.pts.iter().map(at).collect()));
    }
    let traced: Vec<Vec<(f64, f64)>> = crate::boolean::simplify_rings(&rings, CELL as f64 * 0.6)
        .into_iter()
        .map(|r| r.into_iter().map(|p| (p.x, p.y)).collect())
        .collect();
    if !traced.is_empty() {
        return traced;
    }
    // Tiny punctuation (`.`, `,`, `'`) can cover fewer than 4 grid cells; fall
    // back to a padded bounding box so selection/bounds/overlap still see it.
    let (a, b, c, d) = (
        x0 as f64 - CELL as f64,
        y0 as f64 - CELL as f64,
        x1 as f64 + CELL as f64,
        y1 as f64 + CELL as f64,
    );
    vec![vec![(a, b), (c, b), (c, d), (a, d)]]
}

/// How tall the capitals stand: an H's, else the tallest capital's, else
/// the tallest letter's.
fn cap_height(glyphs: &BTreeMap<char, Glyph>) -> f64 {
    let above = |g: &Glyph| g.top - g.baseline;
    ['H', 'I', 'E']
        .iter()
        .find_map(|c| glyphs.get(c).map(above).filter(|&h| h > 0.0))
        .or_else(|| {
            glyphs
                .iter()
                .filter(|(c, _)| c.is_uppercase())
                .map(|(_, g)| above(g))
                .filter(|&h| h > 0.0)
                .reduce(f64::max)
        })
        .or_else(|| glyphs.values().map(above).filter(|&h| h > 0.0).reduce(f64::max))
        .unwrap_or(0.0)
}

// ---------------------------------------------------------------------
// The fonts lettering can use.

struct Fonts {
    fonts: Vec<Arc<BxFont>>,
    /// Changes when one's added (what's cached for them is made again).
    generation: usize,
    /// The ones with ZigZag (or in `ZIGZAG_FONT_DIR`) have been read.
    bundled: bool,
}

fn fonts() -> &'static RwLock<Fonts> {
    static FONTS: RwLock<Fonts> = RwLock::new(Fonts {
        fonts: Vec::new(),
        generation: 0,
        bundled: false,
    });
    &FONTS
}

fn with_bundled() {
    if fonts().read().unwrap_or_else(|e| e.into_inner()).bundled {
        return;
    }
    let files = crate::svg::bundled_font_dir().map(|d| font_files(&d)).unwrap_or_default();
    let read: Vec<BxFont> = files.iter().filter_map(|f| BxFont::open(f).ok()).collect();
    let mut w = fonts().write().unwrap_or_else(|e| e.into_inner());
    if w.bundled {
        return;
    }
    w.bundled = true;
    for f in read {
        put(&mut w, f);
    }
}

fn put(w: &mut Fonts, font: BxFont) -> Arc<BxFont> {
    let font = Arc::new(font);
    w.fonts.retain(|f| !f.name.eq_ignore_ascii_case(&font.name));
    w.fonts.push(font.clone());
    w.fonts.sort_by_key(|f| f.name.to_lowercase());
    w.generation += 1;
    font
}

/// The BX files in `dir` and the folders in it, sorted.
pub fn font_files(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    crate::svg::files_in(dir, &is_bx)
}

/// Whether a file is named as a BX font.
pub fn is_bx(path: &std::path::Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("bx"))
}

/// Register an already-parsed BX font (one of the same name is replaced).
pub fn insert_font(font: BxFont) -> Arc<BxFont> {
    with_bundled();
    put(&mut fonts().write().unwrap_or_else(|e| e.into_inner()), font)
}

/// Let lettering use the BX font in this file (one of the same name is
/// replaced).
pub fn add_font(path: &std::path::Path) -> Result<Arc<BxFont>> {
    let font = BxFont::open(path)?;
    Ok(insert_font(font))
}

/// Let lettering use the ones in these files that can be read (an app's
/// kept fonts, at launch). They're read on several threads: a folder added
/// whole can leave hundreds, and the window waits for them.
pub fn use_fonts(files: &[std::path::PathBuf]) {
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
    let each = files.len().div_ceil(threads).max(1);
    let read: Vec<BxFont> = std::thread::scope(|s| {
        let parts: Vec<_> = files
            .chunks(each)
            .map(|part| s.spawn(move || part.iter().filter_map(|f| BxFont::open(f).ok()).collect::<Vec<_>>()))
            .collect();
        parts.into_iter().flat_map(|p| p.join().unwrap_or_default()).collect()
    });
    // (In the files' order: of two with one name, the last is used.)
    for font in read {
        insert_font(font);
    }
}

/// The BX font lettering knows by this name.
pub fn font(name: &str) -> Option<Arc<BxFont>> {
    with_bundled();
    let name = name.trim();
    fonts()
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .fonts
        .iter()
        .find(|f| f.name.eq_ignore_ascii_case(name))
        .cloned()
}

/// The BX fonts lettering can use, by name.
pub fn names() -> Vec<String> {
    with_bundled();
    fonts().read().unwrap_or_else(|e| e.into_inner()).fonts.iter().map(|f| f.name.clone()).collect()
}

/// Changes whenever a BX font is added.
pub fn generation() -> usize {
    with_bundled();
    fonts().read().unwrap_or_else(|e| e.into_inner()).generation
}

/// Whether text set in `font` is a BX font's.
pub fn is_stitch_font(font: &str) -> bool {
    font_of_family(font).is_some()
}

/// Parse the first family name from a CSS `font-family` list, honoring
/// single/double quotes and backslash escapes (preserving inch marks or
/// commas inside quoted names).
fn first_css_family(family: &str) -> Option<String> {
    let s = family.trim();
    let mut chars = s.chars();
    let first = chars.next()?;
    if first == '\'' || first == '"' {
        let mut out = String::new();
        let mut escaped = false;
        for c in chars {
            if escaped {
                out.push(c);
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == first {
                break;
            } else {
                out.push(c);
            }
        }
        Some(out)
    } else {
        Some(s.split(',').next()?.trim().to_string())
    }
}

/// The BX font a `font-family` list names first (`'Name', sans-serif`).
pub fn font_of_family(family: &str) -> Option<Arc<BxFont>> {
    let first = first_css_family(family)?;
    font(&first)
}

// ---------------------------------------------------------------------
// Laying out lettering in a BX font.

/// How wide a space is, in capitals' height.
pub const SPACE: f64 = 0.33;

/// Text laid out in a BX font: its letters' stitches, and where each
/// letter is (design units, the text's transform applied).
#[derive(Clone, Debug, Default)]
pub struct Laid {
    /// Needle points, run by run.
    pub runs: Vec<Polyline>,
    /// Each letter's outline (the hull of its needle points).
    pub outlines: Vec<Polyline>,
    /// Each character of the text (spaces too, not line ends): its index,
    /// and the caret lines (top, bottom) before and after it.
    pub boxes: Vec<(usize, (P, P), (P, P))>,
    /// The characters it hasn't got (not laid out).
    pub missing: Vec<char>,
}

fn family_of(span: &usvg::TextSpan) -> Option<String> {
    span.font().families().iter().find_map(|f| match f {
        usvg::FontFamily::Named(n) => Some(n.clone()),
        _ => None,
    })
}

/// The BX font a text is set in, if it's set in one.
pub fn text_font(text: &usvg::Text) -> Option<Arc<BxFont>> {
    let span = text.chunks().first()?.spans().first()?;
    font(&family_of(span)?)
}

/// A letter placed: the transform from font units to the text's space.
#[derive(Clone, Copy)]
struct Place {
    /// Where the letter's baseline starts (its left), the text's space.
    at: P,
    /// Along the baseline (unit length).
    dir: P,
    /// Text units per font unit.
    k: f64,
}

impl Place {
    /// Font units (from the letter's left, on its baseline, y up) to the
    /// text's space (y down).
    fn map(&self, x: f64, y: f64) -> P {
        let (ux, uy) = (self.dir.x, self.dir.y);
        // (Up is the baseline's left turn in a y-down space.)
        let (nx, ny) = (uy, -ux);
        P::new(
            self.at.x + (ux * x + nx * y) * self.k,
            self.at.y + (uy * x + ny * y) * self.k,
        )
    }
}

/// Lay out a text set in a BX font. None when it isn't.
pub fn lay_out(text: &usvg::Text) -> Option<Laid> {
    let font = text_font(text)?;
    let ts = text.abs_transform();
    let to_units = |p: P| {
        let (x, y) = (p.x, p.y);
        P::new(
            (ts.sx as f64 * x + ts.kx as f64 * y + ts.tx as f64) * crate::svg::PX_TO_UNITS,
            (ts.ky as f64 * x + ts.sy as f64 * y + ts.ty as f64) * crate::svg::PX_TO_UNITS,
        )
    };
    let dx = text.dx();
    let mut laid = Laid::default();
    // (Where the last line left off, for a line that doesn't say.)
    let mut pen = P::new(0.0, 0.0);
    // How far along the words it is, a line's end counted (as `boxes` has
    // it), and how far along `dx`, which has nothing for one.
    let (mut index, mut drawn) = (0usize, 0usize);
    for chunk in text.chunks() {
        let Some(span) = chunk.spans().first() else {
            let n = chunk.text().chars().count();
            index += n + 1;
            drawn += n;
            continue;
        };
        let size = span.font_size().get() as f64;
        let k = size / font.cap;
        let spacing = span.letter_spacing() as f64;
        let chars: Vec<char> = chunk.text().chars().collect();
        // Each character's advance (with its kerning before it).
        let advances: Vec<(f64, f64)> = chars
            .iter()
            .enumerate()
            .map(|(j, &c)| {
                let kern = dx.get(drawn + j).copied().unwrap_or(0.0) as f64;
                let w = match font.glyph(c) {
                    Some(g) => g.width() * k,
                    None if is_space(c) => SPACE * size,
                    None => 0.0,
                };
                (kern, w + spacing)
            })
            .collect();
        let total: f64 = advances.iter().map(|(kern, w)| kern + w).sum();
        let shift = match chunk.anchor() {
            usvg::TextAnchor::Start => 0.0,
            usvg::TextAnchor::Middle => total / 2.0,
            usvg::TextAnchor::End => total,
        };
        if let (Some(x), Some(y)) = (chunk.x(), chunk.y()) {
            pen = P::new(x as f64, y as f64);
        } else if let Some(x) = chunk.x() {
            pen.x = x as f64;
        } else if let Some(y) = chunk.y() {
            pen.y = y as f64;
        }
        let start = pen;
        let place = |s: f64| -> Option<Place> {
            match chunk.text_flow() {
                usvg::TextFlow::Linear => Some(Place {
                    at: P::new(start.x + s - shift, start.y),
                    dir: P::new(1.0, 0.0),
                    k,
                }),
                usvg::TextFlow::Path(_) => None,
            }
        };
        let path = match chunk.text_flow() {
            usvg::TextFlow::Path(p) => Some(Along::new(&p)),
            usvg::TextFlow::Linear => None,
        };
        let mut s = 0.0;
        for (j, &c) in chars.iter().enumerate() {
            let (kern, adv) = advances[j];
            s += kern;
            let glyph = font.glyph(c);
            if glyph.is_none() && !is_space(c) && !laid.missing.contains(&c) {
                laid.missing.push(c);
            }
            let w = adv - spacing;
            // Where it goes: on a path, its middle where along it that is.
            let at = match &path {
                Some(along) => along.as_ref().and_then(|a| a.place(s - shift, w, k)),
                None => place(s),
            };
            if let Some(at) = at {
                let (asc, desc) = (font.cap * 1.1, font.cap * 0.3);
                let line = |x: f64| (to_units(at.map(x, asc)), to_units(at.map(x, -desc)));
                laid.boxes.push((index + j, line(0.0), line(w / k)));
                if let Some(g) = glyph {
                    let point = |&(x, y): &(i32, i32)| {
                        to_units(at.map(x as f64 - g.left, y as f64 - g.baseline))
                    };
                    for run in &g.runs {
                        laid.runs.push(run.iter().map(point).collect());
                    }
                    let corner = |&(x, y): &(f64, f64)| to_units(at.map(x - g.left, y - g.baseline));
                    laid.outlines
                        .extend(g.outline().iter().map(|r| r.iter().map(corner).collect::<Polyline>()));
                }
            }
            s += adv;
        }
        // (The next line, if it doesn't say where, starts after this one.)
        pen.x += s - shift;
        index += chars.len() + 1;
        drawn += chars.len();
    }
    Some(laid)
}

/// A text's path, to place letters along.
struct Along {
    /// Points along it and how far along each is (text units).
    pts: Vec<(P, f64)>,
    start: f64,
}

impl Along {
    fn new(p: &usvg::TextPath) -> Option<Along> {
        let lines = crate::svg::flatten_path(p.path(), usvg::Transform::identity());
        let (line, closed) = lines.into_iter().next()?;
        // (Flattened in design units: back to the text's.)
        let mut line: Vec<P> = line.iter().map(|q| *q * (1.0 / crate::svg::PX_TO_UNITS)).collect();
        if closed && line.len() >= 2 && line.first() != line.last() {
            line.push(line[0]);
        }
        let mut pts = Vec::with_capacity(line.len());
        let mut d = 0.0;
        for (k, q) in line.iter().enumerate() {
            if k > 0 {
                d += line[k - 1].dist(*q);
            }
            pts.push((*q, d));
        }
        (pts.len() >= 2).then_some(Along {
            pts,
            start: p.start_offset() as f64,
        })
    }

    /// A letter `w` wide whose left is `s` along (from the start offset):
    /// its middle on the path, along it there. None off either end.
    fn place(&self, s: f64, w: f64, k: f64) -> Option<Place> {
        let mid = self.start + s + w / 2.0;
        let len = self.pts.last()?.1;
        if mid < 0.0 || mid > len {
            return None;
        }
        let i = self.pts.partition_point(|(_, d)| *d < mid).clamp(1, self.pts.len() - 1);
        let ((a, da), (b, db)) = (self.pts[i - 1], self.pts[i]);
        let t = if db > da { (mid - da) / (db - da) } else { 0.0 };
        let at = a + (b - a) * t;
        let dir = (b - a) * (1.0 / a.dist(b).max(1e-9));
        Some(Place {
            at: at - dir * (w / 2.0),
            dir,
            k,
        })
    }
}

/// A font for tests, its letters bars of satin 3 mm wide: I, L, T, E, H
/// and O, 20 mm tall.
#[cfg(test)]
pub(crate) fn test_font(name: &str) -> BxFont {
    let (w, h, b) = (480, 800, 120);
    let up = |x: i32| (0..=h / 16).map(|i| (x + if i % 2 == 0 { 0 } else { b }, i * 16)).collect::<Vec<_>>();
    let along = |y: i32, to: i32| (0..=to / 16).map(|i| (i * 16, y + if i % 2 == 0 { 0 } else { b })).collect::<Vec<_>>();
    let (left, right, foot, mid, head) = (up(0), up(w - b), along(0, w), along((h - b) / 2, w), along(h - b, w));
    let letters = [
        ('I', b, vec![left.clone()]),
        ('L', w, vec![left.clone(), foot.clone()]),
        ('T', w, vec![head.clone(), up((w - b) / 2)]),
        ('E', w, vec![left.clone(), foot.clone(), mid.clone(), head.clone()]),
        ('H', w, vec![left.clone(), mid, right.clone()]),
        ('O', w, vec![left, foot, right, head]),
    ];
    let glyph = |wide: i32, runs: Vec<Vec<(i32, i32)>>| Glyph {
        runs,
        left: -40.0,
        right: wide as f64 + 40.0,
        baseline: 0.0,
        top: h as f64,
        bottom: 0.0,
        outline: OnceLock::new(),
    };
    BxFont {
        name: name.into(),
        copyright: None,
        usage: None,
        glyphs: letters.into_iter().map(|(c, wide, runs)| (c, glyph(wide, runs))).collect(),
        cap: h as f64,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Embrilliance's free stitch-based fonts (Embrilliance-JimsFonts-11-19,
    /// from embrilliance.com): not kept in the repository. Tests that read
    /// them say so and pass where they aren't.
    pub(crate) fn samples() -> Option<std::path::PathBuf> {
        let dir = std::path::PathBuf::from(std::env::var_os("ZIGZAG_BX_SAMPLES")?);
        dir.is_dir().then_some(dir)
    }

    #[test]
    fn lettering_in_a_bx_font_sews_its_letters() {
        use crate::document::{Document, TextSpec};
        let Some(dir) = samples() else {
            eprintln!("ZIGZAG_BX_SAMPLES not set: skipped");
            return;
        };
        let font = add_font(&dir.join("Textured Font.bx")).unwrap();
        assert!(names().contains(&font.name));
        let mut d = Document::empty();
        let spec = TextSpec {
            text: "Hag".into(),
            font: font.name.clone(),
            size_mm: 20.0,
            spacing_mm: 0.0,
            ..TextSpec::default()
        };
        let i = d.add_lettering(&spec, (0.0, 0.0)).unwrap();
        let s = d.shapes[i].clone();
        let st = s.stitches.clone().expect("its letters' stitches");
        let points = |c: char| font.glyphs[&c].runs.iter().map(Vec::len).sum::<usize>();
        let want: usize = "Hag".chars().map(points).sum();
        // (Points that land on one another kept once, on 0.01 mm.)
        assert!(st.count() <= want && st.count() * 100 >= want * 98, "{} of {want}", st.count());
        // The H 20 mm tall; the g's tail below the line.
        let b = crate::svg::shapes_bounds(&d.shapes[i..=i]);
        let (h, g) = (&font.glyphs[&'H'], &font.glyphs[&'g']);
        let k = 200.0 / font.cap;
        let tall = (h.top - h.baseline) * k + (g.baseline - g.bottom) * k;
        assert!((b.height() - tall).abs() < 3.0, "{} vs {tall}", b.height());
        // Letters side by side, as wide as they are.
        let wide: f64 = "Hag".chars().map(|c| font.glyphs[&c].width() * k).sum();
        assert!((b.width() - wide).abs() < 3.0, "{} vs {wide}", b.width());
        // The caret between each.
        let c = d.carets(i);
        assert_eq!(c.at.len(), 4);
        assert!(c.at.windows(2).all(|w| w[0].0.x < w[1].0.x), "{:?}", c.at);
        // Sewn as they are.
        assert!(d.plan().stitch_count() >= st.count());
        // Kept with the design: opened where the font isn't, it sews the
        // same letters.
        let svg = d.to_svg().unwrap();
        assert!(svg.contains(crate::edited::ATTR));
        let elsewhere = svg.replace(&font.name, "No Such BX Font");
        let e = Document::from_svg(&elsewhere, "x", None).unwrap();
        let j = e.shapes.iter().position(|t| t.id == s.id).unwrap();
        assert_eq!(e.shapes[j].stitches.as_ref().map(|t| t.count()), Some(st.count()));
        // Typed again, its letters are the new text's.
        let mut spec = d.lettering(i).unwrap();
        spec.text = "Hagg".into();
        d.set_lettering(i, &spec).unwrap();
        let i = d.shapes.iter().position(|t| t.id == s.id).unwrap();
        let more = d.shapes[i].stitches.as_ref().unwrap().count();
        assert!(more > st.count() + points('g') * 9 / 10, "{more}");
    }

    #[test]
    fn bx_lettering_follows_an_arc_and_its_kerning() {
        use crate::document::{Document, TextSpec};
        let Some(dir) = samples() else {
            eprintln!("ZIGZAG_BX_SAMPLES not set: skipped");
            return;
        };
        let font = add_font(&dir.join("BlockishFont.bx")).unwrap();
        let set = |spec: TextSpec| {
            let mut d = Document::empty();
            let i = d.add_lettering(&spec, (0.0, 0.0)).unwrap();
            let b = crate::svg::shapes_bounds(&d.shapes[i..=i]);
            let n = d.shapes[i].stitches.as_ref().map_or(0, |s| s.count());
            (b, n, d.carets(i))
        };
        let flat = TextSpec {
            text: "HOLA".into(),
            font: font.name.clone(),
            size_mm: 20.0,
            spacing_mm: 0.0,
            ..TextSpec::default()
        };
        let (straight, n, _) = set(flat.clone());
        // Over an arc: every letter, the line bowed (taller, as its ends
        // drop), and the carets along it.
        let (bowed, m, carets) = set(TextSpec { arc_mm: 40.0, ..flat.clone() });
        assert!(m * 100 >= n * 99 && m <= n, "{m} of {n}");
        assert!(bowed.height() > straight.height() + 20.0, "{bowed:?} vs {straight:?}");
        assert_eq!(carets.at.len(), 5);
        // Kerned 3 mm apart before the L: 3 mm wider.
        let (kerned, _, _) = set(TextSpec { kern: vec![(2, 3.0)], ..flat });
        assert!((kerned.width() - straight.width() - 30.0).abs() < 1.0, "{kerned:?} vs {straight:?}");
    }

    #[test]
    fn a_letters_outline_is_where_it_is_stitched() {
        let Some(dir) = samples() else {
            eprintln!("ZIGZAG_BX_SAMPLES not set: skipped");
            return;
        };
        let area = |r: &[(f64, f64)]| {
            r.iter().zip(r.iter().cycle().skip(1)).map(|(a, b)| a.0 * b.1 - b.0 * a.1).sum::<f64>() / 2.0
        };
        for file in ["BlockishFont.bx", "Almost Fancy Font.bx", "Textured Font.bx"] {
            let f = BxFont::open(&dir.join(file)).unwrap();
            for (c, g) in &f.glyphs {
                let outline = g.outline();
                assert!(!outline.is_empty(), "{file} {c}");
                // Every needle point is in (or on) it.
                let pts: Vec<P> = g.runs.iter().flatten().map(|&(x, y)| P::new(x as f64, y as f64)).collect();
                let hull = crate::geom::convex_hull(&pts);
                let filled: f64 = outline.iter().map(|r| area(r)).sum::<f64>().abs();
                let around = area(&hull.iter().map(|p| (p.x, p.y)).collect::<Vec<_>>()).abs();
                assert!(filled <= around * 1.15, "{file} {c}: {filled} of {around}");
            }
            // A script H is mostly not stitched inside its hull; an o has
            // its eye.
            let h = &f.glyphs[&'H'];
            let pts: Vec<P> = h.runs.iter().flatten().map(|&(x, y)| P::new(x as f64, y as f64)).collect();
            let around = area(&crate::geom::convex_hull(&pts).iter().map(|p| (p.x, p.y)).collect::<Vec<_>>()).abs();
            let filled: f64 = h.outline().iter().map(|r| area(r)).sum::<f64>().abs();
            assert!(filled < around * 0.85, "{file} H: {filled} of {around}");
            let o = &f.glyphs[&'o'];
            let o_outline = o.outline();
            let holes = o_outline
                .iter()
                .filter(|r| area(r).signum() != area(&o_outline[0]).signum())
                .count();
            assert!(holes >= 1, "{file} o: {} rings", o_outline.len());
        }
    }

    #[test]
    fn names_lose_their_copy_number() {
        assert_eq!(plain_name("BlockishFont (1)"), "BlockishFont");
        assert_eq!(plain_name("Almost Fancy Font"), "Almost Fancy Font");
        assert_eq!(plain_name("Size (2in)"), "Size (2in)");
    }

    #[test]
    fn not_a_bx_file_is_refused() {
        assert!(BxFont::parse(b"PK\x03\x04", "x").is_err());
        assert!(BxFont::parse(b"BX001 and nothing else", "x").is_err());
    }

    #[test]
    fn the_free_fonts_read_whole() {
        let Some(dir) = samples() else {
            eprintln!("ZIGZAG_BX_SAMPLES not set: skipped");
            return;
        };
        for (file, name, letters) in [
            ("BlockishFont.bx", "BlockishFont", 90),
            ("Almost Fancy Font.bx", "JDJ Almost Fancy Font", 69),
            ("Textured Font.bx", "Textured Font", 75),
        ] {
            let f = BxFont::open(&dir.join(file)).unwrap();
            assert_eq!(f.name, name);
            assert_eq!(f.glyphs.len(), letters, "{file}");
            assert!(f.usage.as_deref().unwrap_or("").contains("do not sell"), "{:?}", f.usage);
            assert!(f.copyright.as_deref().unwrap_or("").contains("2019"));
            // Capitals between 15 and 30 mm, as digitized.
            let cap_mm = f.cap * UNIT_MM;
            assert!((15.0..30.0).contains(&cap_mm), "{file}: {cap_mm}");
            // A g hangs below its baseline; an o sits on it; quotation
            // marks are above it.
            let (g, o, h) = (&f.glyphs[&'g'], &f.glyphs[&'o'], &f.glyphs[&'H']);
            assert!(g.bottom < g.baseline - 0.15 * f.cap, "{file}");
            assert!((o.bottom - o.baseline).abs() < 0.08 * f.cap, "{file}");
            assert!((h.bottom - h.baseline).abs() < 0.05 * f.cap, "{file}");
            let q = &f.glyphs[&'"'];
            assert!(q.bottom > q.baseline + 0.4 * f.cap, "{file}");
            // Capitals and small letters both, each a letter's worth of
            // stitches.
            assert!(f.glyphs.contains_key(&'A') && f.glyphs.contains_key(&'a'));
            for (c, g) in &f.glyphs {
                let n: usize = g.runs.iter().map(Vec::len).sum();
                assert!(n >= 10, "{file} {c}: {n}");
            }
        }
    }

    #[test]
    fn bx_parser_edge_cases_and_transform_do_not_corrupt_glyphs() {
        // Numeric-ID entry whose first 4 bytes look larger than the remaining slice
        // must fall back to the 2-byte numeric ID + 4-byte value length form.
        let mut buf = Vec::new();
        buf.extend_from_slice(&[0x05, 0x00, 0xFF, 0xFF, 0x00, 0x00]); // id=5, len-probe=0xFFFF0005 > slice
        buf.extend_from_slice(&3u32.to_le_bytes()); // vlen=3
        buf.extend_from_slice(b"AU\0");
        let (name, val, end) = entry(&buf, 0).expect("numeric-id fallback");
        assert!(name.is_none());
        assert_eq!(val, b"AU\0");
        assert_eq!(end, buf.len());

        // record_end rejects unreasonable entry counts rather than truncating silently.
        let mut bad_rec = b"IDMDTL".to_vec();
        bad_rec.extend_from_slice(&20_000u32.to_le_bytes());
        assert!(record_end(&bad_rec, 0).is_none());

        // Windows-1252 text decoding preserves accented Latin characters.
        assert_eq!(decode_text(&[0xE9, 0x20, 0x80]), "é €");

        // CSS font-family parsing keeps inch marks inside quoted names and commas.
        assert_eq!(first_css_family(r#"'Block 1"', sans-serif"#).as_deref(), Some(r#"Block 1""#));
        assert_eq!(first_css_family(r#""Maker's Script", cursive"#).as_deref(), Some("Maker's Script"));

        // Tiny punctuation still produces a non-empty fallback outline, and huge
        // coordinate spans return empty without integer overflow.
        let tiny = vec![vec![(0, 0), (2, 2)]];
        assert!(!stitched_outline(&tiny).is_empty());
        let huge = vec![vec![(i32::MIN / 2, 0), (i32::MAX / 2, 0)]];
        assert!(stitched_outline(&huge).is_empty());

        // Synthetic BX font registered once: rotating and scaling must not
        // double-transform stitches, and scaling without the font installed
        // must preserve stored data-zigzag-stitches.
        let mut glyphs = BTreeMap::new();
        let h_runs = vec![
            vec![(0, 0), (0, 400)],
            vec![(200, 0), (200, 400)],
            vec![(0, 200), (200, 200)],
        ];
        glyphs.insert(
            'H',
            Glyph {
                runs: h_runs,
                left: 0.0,
                right: 200.0,
                baseline: 0.0,
                top: 400.0,
                bottom: 0.0,
                outline: OnceLock::new(),
            },
        );
        let fname = "ZZTestBXTransformFont";
        insert_font(BxFont {
            name: fname.into(),
            copyright: None,
            usage: None,
            glyphs,
            cap: 400.0,
        });
        let mut d = crate::document::Document::empty();
        let spec = crate::document::TextSpec {
            text: "H".into(),
            font: fname.into(),
            size_mm: 10.0,
            spacing_mm: 0.0,
            ..Default::default()
        };
        let i = d.add_lettering(&spec, (0.0, 0.0)).unwrap();
        // Rotate 90° clockwise: height (10 mm) becomes width (~10 mm), width (5 mm) becomes height (~5 mm).
        d.transform(&[i], [0.0, 1.0, -1.0, 0.0, 0.0, 0.0]).unwrap();
        let st = d.shapes[i].stitches.as_ref().expect("live BX stitches");
        let mut b = crate::geom::Bounds::empty();
        for run in st.runs() {
            for &p in run {
                b.add(p);
            }
        }
        assert!(
            b.width() > b.height() * 1.5,
            "90° rotation must not be applied twice: width={} height={}",
            b.width(),
            b.height()
        );
        // Saved SVG opened on a machine without the BX font keeps its stitches on scale.
        let svg = d.to_svg().unwrap().replace(fname, "ZZMissingBXFontXYZ");
        let mut missing = crate::document::Document::from_svg(&svg, "m", None).unwrap();
        let j = missing.shapes.iter().position(|s| s.stitches.is_some()).unwrap();
        let before_count = missing.shapes[j].stitches.as_ref().unwrap().count();
        missing.transform(&[j], [1.5, 0.0, 0.0, 1.5, 0.0, 0.0]).unwrap();
        assert_eq!(
            missing.shapes[j].stitches.as_ref().map(|s| s.count()),
            Some(before_count),
            "scaling saved BX lettering without the font installed must preserve its stitches"
        );
    }

    /// A font made up here, of a letter H and a letter I.
    fn made_up(name: &str) -> String {
        let glyph = |runs: Vec<Vec<(i32, i32)>>, right: f64| Glyph {
            runs,
            left: 0.0,
            right,
            baseline: 0.0,
            top: 400.0,
            bottom: 0.0,
            outline: OnceLock::new(),
        };
        // (Zigzags, as a satin letter is sewn.)
        let stem = |x: i32| (0..=40).map(|k| (x + if k % 2 == 0 { 0 } else { 60 }, k * 10)).collect::<Vec<_>>();
        let bar = (0..=20).map(|k| (k * 10, if k % 2 == 0 { 170 } else { 230 })).collect::<Vec<_>>();
        insert_font(BxFont {
            name: name.into(),
            copyright: None,
            usage: None,
            glyphs: BTreeMap::from([
                ('H', glyph(vec![stem(0), bar, stem(200)], 260.0)),
                ('I', glyph(vec![stem(0)], 60.0)),
            ]),
            cap: 400.0,
        });
        name.into()
    }

    #[test]
    fn kerning_on_later_lines_moves_its_own_letter() {
        use crate::document::{Align, Document, TextSpec};
        let font = made_up("ZZTestBXKernLines");
        for (text, from) in [("HH\nHHI", 3), ("HH\nI\nHHI", 5)] {
            let set = |kern: Vec<(usize, f64)>| {
                let mut d = Document::empty();
                let spec = TextSpec {
                    text: text.into(),
                    font: font.clone(),
                    size_mm: 20.0,
                    align: Align::Left,
                    kern,
                    ..TextSpec::default()
                };
                let i = d.add_lettering(&spec, (0.0, 0.0)).unwrap();
                let lefts = |d: &Document, i| {
                    let boxes = d.glyph_boxes(i);
                    boxes.iter().filter(|b| b.chars.start >= from).map(|b| b.left_mid().x).collect::<Vec<_>>()
                };
                let e = Document::from_svg(&d.to_svg().unwrap(), "t", None).unwrap();
                (lefts(&d, i), lefts(&e, 0))
            };
            let (plain, _) = set(vec![]);
            for at in [1, 2] {
                let (kerned, reopened) = set(vec![(from + at, 5.0)]);
                for got in [kerned, reopened] {
                    let moved: Vec<f64> = plain.iter().zip(&got).map(|(a, b)| (b - got[0]) - (a - plain[0])).collect();
                    assert_eq!(moved.len(), 3);
                    for (k, m) in moved.iter().enumerate() {
                        let want = if k >= at { 50.0 } else { 0.0 };
                        assert!((m - want).abs() < 1.0, "{text:?} at {at}: {moved:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn set_as_satin_it_covers_its_outline_and_sews_the_same() {
        use crate::document::{Document, TextSpec};
        use crate::params::Kind;
        let font = made_up("ZZTestBXSatinCover");
        let ground = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="60mm" viewBox="0 0 100 60"><rect width="100" height="60" fill="#0a0"/></svg>"##;
        let mut d = Document::from_svg(ground, "g", None).unwrap();
        let spec = TextSpec { text: "HI".into(), font, size_mm: 20.0, ..TextSpec::default() };
        let i = d.add_lettering(&spec, (0.0, 0.0)).unwrap();
        d.shapes[i].params.kind = Some(Kind::Fill);
        let filled = d.plan();
        d.shapes[i].params.kind = Some(Kind::Satin);
        let satin = d.plan();
        assert_eq!(filled.stitch_count(), satin.stitch_count());
        // No columns are looked for in it, which take long to find.
        let s = &d.shapes[i];
        assert!(s.is_stitched_area());
        let crate::svg::Geometry::Fill { rings, .. } = &s.geometry else { panic!("an outline") };
        assert_eq!(&crate::design::coverage(s).unwrap().0, rings);
        let opt = d.plan_options();
        assert!(!crate::checks::sews_as_satin(s, &opt));
        // A border's stitches edited by hand still leave its middle open.
        let mut border = s.clone();
        border.params.border = Some(true);
        assert!(border.params.is_border() && !border.is_stitched_area());
        let with = crate::design::coverage(&border).unwrap();
        border.stitches = None;
        assert_eq!(with.0, crate::design::coverage(&border).unwrap().0);
        // Without stitches of its own, it's a satin like any other.
        let mut own = s.clone();
        own.stitches = None;
        assert!(!own.is_stitched_area());
        assert_ne!(&crate::design::coverage(&own).unwrap().0, rings);
    }
}

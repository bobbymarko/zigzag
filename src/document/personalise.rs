//! Personalised copies of one design (File › Export › Export Names…): the most
//! common custom order (an Etsy listing with a personalisation box) is one
//! design with a different name on each, which otherwise means retyping
//! the name and exporting once per order.
//!
//! A list of names (one a line, or a CSV such as Etsy's sold-order-items
//! export, whose personalisation is in its own column or in Variations)
//! is set, one name at a time, in a text object of the design, in that
//! text's font, height and settings, and each copy is written to its own
//! machine file (and worksheet) named after the name. Each name is checked
//! as it's set: wider than the hoop, letters too small to read, letters
//! the font hasn't got. These are warnings: the file is written anyway.
//!
//! The work is spread over the computer's cores (each name is set and
//! planned on its own), so a long list doesn't take a core's time per
//! name, and the studio does it on worker threads (see
//! `studio/personalise.rs`).

use super::Document;
use crate::design::{Design, PlanCache};
use crate::geom::{Bounds, P};
use crate::params::Kind;
use crate::svg::{self, Geometry};
use anyhow::{Result, anyhow, bail};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;

/// Letters shorter than this (mm) are hard to read stitched: the size
/// the design checks hold lettering to (see `checks`).
pub const LEGIBLE_MM: f64 = 5.0;

/// The most characters a file name is given (before its extension):
/// machines show only the first few, and a name is what tells the files
/// apart.
const STEM_MOST: usize = 40;

/// What Etsy puts in a personalisation field nobody filled in.
const NOT_REQUESTED: &str = "not requested on this item";

/// The names in `text`: a list one a line, or a CSV with a header row that
/// has a personalisation column (Etsy's sold-order-items export has it in
/// Variations, as `Personalization:Emma`), or a Name or Text column. Blank
/// lines and empty personalisations are left out, and so is a name that
/// comes again (it would be the same file).
pub fn read_names(text: &str) -> Vec<String> {
    let text = text.trim_start_matches('\u{feff}');
    let sep = table_separator(text);
    let rows = csv_rows(text, sep);
    let names: Vec<String> = match rows.first().and_then(|h| csv_column(h)) {
        Some(col) => rows
            .iter()
            .skip(1)
            .filter_map(|r| r.get(col.0))
            .filter_map(|cell| match col.1 {
                Column::Variations => personalisation_in(cell),
                Column::Plain => Some(cell.clone()),
            })
            .collect(),
        // (Not a table: a name a line, commas and all — including classic CR endings.)
        None => text
            .replace("\r\n", "\n")
            .split(['\n', '\r'])
            .map(str::to_string)
            .collect(),
    };
    tidy_names(names)
}

/// Detect TSV vs CSV from the first line: use tab when tabs appear outside quotes
/// and commas do not.
fn table_separator(text: &str) -> char {
    let mut quoted = false;
    let mut has_tab = false;
    let mut has_comma = false;
    for c in text.chars() {
        match (quoted, c) {
            (_, '"') => quoted = !quoted,
            (false, '\n' | '\r') => break,
            (false, '\t') => has_tab = true,
            (false, ',') => has_comma = true,
            _ => {}
        }
    }
    if has_tab && !has_comma { '\t' } else { ',' }
}

/// Names as given, tidied: spaces round each line taken off, empty ones
/// (and Etsy's "Not requested on this item.") left out, and each name
/// once (it would be the same file).
pub fn tidy_names(names: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for n in names {
        // (A personalisation over two lines is a name of two lines; spaces
        // round it, and round each line, are nobody's.)
        let n = n
            .replace("\r\n", "\n")
            .split(['\n', '\r'])
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        if n.is_empty() || n.to_lowercase().trim_end_matches('.') == NOT_REQUESTED {
            continue;
        }
        if seen.insert(n.clone()) {
            out.push(n);
        }
    }
    out
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Column {
    /// The cell is the name.
    Plain,
    /// The cell is Etsy's variations, `Key:Value,Key:Value`.
    Variations,
}

/// Which column of a CSV header holds the names, if it's a CSV with one.
fn csv_column(header: &[String]) -> Option<(usize, Column)> {
    if header.len() < 2 {
        return None;
    }
    let low: Vec<String> = header.iter().map(|h| h.trim().to_lowercase()).collect();
    let find = |f: &dyn Fn(&str) -> bool| low.iter().position(|h| f(h));
    find(&|h| h.contains("personali"))
        .map(|i| (i, Column::Plain))
        .or_else(|| find(&|h| h == "variations").map(|i| (i, Column::Variations)))
        .or_else(|| {
            find(&|h| matches!(h, "name" | "names" | "text" | "lettering")).map(|i| (i, Column::Plain))
        })
}

/// The personalisation among Etsy's variations (`Size:Large,
/// Personalization:Emma Rose`), up to the next `Key:` that follows a comma.
fn personalisation_in(cell: &str) -> Option<String> {
    // (Found in the cell as it is, whatever its case: a lowercased copy's
    // offsets aren't the cell's, where a letter's lowercase is longer or
    // shorter than it.)
    let at = ["personalization:", "personalisation:"].iter().find_map(|k| {
        cell.as_bytes()
            .windows(k.len())
            .position(|w| w.eq_ignore_ascii_case(k.as_bytes()))
            .map(|i| i + k.len())
    })?;
    let rest = &cell[at..];
    // The next variation: a comma, then a few words and a colon.
    let mut end = rest.len();
    for (i, _) in rest.match_indices(',') {
        let after = &rest[i + 1..];
        if let Some(colon) = after.find(':') {
            let key = &after[..colon];
            if !key.is_empty()
                && key.len() <= 40
                && key.chars().all(|c| c.is_alphanumeric() || c == ' ' || c == '-' || c == '_')
            {
                end = i;
                break;
            }
        }
    }
    Some(rest[..end].trim().to_string())
}

/// Rows of delimiter-separated values (comma or tab): fields in double quotes
/// can hold delimiters, line breaks and doubled quotes (RFC 4180).
fn csv_rows(text: &str, sep: char) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match (quoted, c) {
            (true, '"') if chars.peek() == Some(&'"') => {
                field.push('"');
                chars.next();
            }
            (true, '"') => quoted = false,
            (true, c) => field.push(c),
            (false, '"') if field.is_empty() => quoted = true,
            (false, c) if c == sep => row.push(std::mem::take(&mut field)),
            (false, '\r') => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
            }
            (false, '\n') => {
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
            }
            (false, c) => field.push(c),
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    rows
}

/// A file name for `name`, without its extension: letters and numbers
/// (accents taken off), `-` and `_` only, since Brother machines don't
/// list a file whose name has anything else in it. Spaces and line
/// breaks become `_`; anything else is left out. One that doesn't say all
/// of the name's letters (another script's, or more than there's room for)
/// ends in a code made from the whole name: names that would look the same
/// have files of their own, and a name has the same one every time.
pub fn file_stem(name: &str) -> String {
    let mut out = String::new();
    let mut whole = true;
    for c in name.chars() {
        if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
            out.push(c);
        } else if c.is_whitespace() {
            if !out.is_empty() && !out.ends_with('_') {
                out.push('_');
            }
        } else if let Some(plain) = plain_latin(c) {
            out.push_str(&plain);
        } else if c.is_alphanumeric() {
            whole = false;
        }
    }
    let said = out.trim_matches('_');
    if whole && !said.is_empty() && said.len() <= STEM_MOST {
        return crate::formats::bundle::unreserved(said);
    }
    let code = format!("_{:06x}", crate::formats::bundle::crc32(name.as_bytes()) & 0xff_ffff);
    let said = &said[..said.len().min(STEM_MOST - code.len())];
    let said = if said.is_empty() { "name" } else { said.trim_end_matches('_') };
    format!("{said}{code}")
}

/// [`file_stem`] for each name, each different from the others (`Zoe`,
/// `Zoe_2` for Zoë and Zoe; case doesn't tell files apart on most
/// machines' and computers' disks).
pub fn file_stems(names: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(names.len());
    let mut taken = std::collections::HashSet::new();
    for n in names {
        let base = file_stem(n);
        let mut stem = base.clone();
        let mut k = 2;
        while !taken.insert(stem.to_lowercase()) {
            stem = format!("{base}_{k}");
            k += 1;
        }
        out.push(stem);
    }
    out
}

/// Latin letters with accents (and ligatures), by the plain letters they're
/// written as: Unicode's Latin blocks, Vietnamese included.
const PLAIN_LATIN: [(&str, &str); 31] = [
    ("a", "àáâãäåāăąǎǟǡǻȁȃȧḁẚạảấầẩẫậắằẳẵặ"),
    ("ae", "æǣǽ"),
    ("b", "ƀɓḃḅḇ"),
    ("c", "çćĉċčḉ"),
    ("d", "ðďđɖɗḋḍḏḑḓ"),
    ("e", "èéêëēĕėęěǝəȅȇȩḕḗḙḛḝẹẻẽếềểễệ"),
    ("f", "ḟ"),
    ("g", "ĝğġģǥǧǵḡ"),
    ("h", "ĥħȟḣḥḧḩḫẖ"),
    ("i", "ìíîïĩīĭįıǐȉȋḭḯỉị"),
    ("ij", "ĳ"),
    ("j", "ĵǰ"),
    ("k", "ķĸƙǩḱḳḵ"),
    ("l", "ĺļľŀłƚḷḹḻḽ"),
    ("m", "ḿṁṃ"),
    ("n", "ñńņňŉŋǹṅṇṉṋ"),
    ("o", "òóôõöøōŏőơǒǫǭǿȍȏȫȭȯȱṍṏṑṓọỏốồổỗộớờởỡợ"),
    ("oe", "œ"),
    ("p", "ṕṗ"),
    ("r", "ŕŗřȑȓṙṛṝṟ"),
    ("s", "śŝşšșſṡṣṥṧṩ"),
    ("ss", "ß"),
    ("t", "ţťŧțṫṭṯṱẗ"),
    ("th", "þ"),
    ("Th", "Þ"),
    ("u", "ùúûüũūŭůűųưǔǖǘǚǜȕȗṳṵṷṹṻụủứừửữự"),
    ("v", "ṽṿ"),
    ("w", "ŵẁẃẅẇẉẘ"),
    ("x", "ẋẍ"),
    ("y", "ýÿŷȳẏẙỳỵỷỹ"),
    ("z", "źżžƶẑẓẕ"),
];

fn plain_latin(c: char) -> Option<String> {
    let listed = |c: char| PLAIN_LATIN.iter().find(|(_, of)| of.contains(c)).map(|(p, _)| p.to_string());
    listed(c).or_else(|| {
        // A capital. (İ is an i and a dot in lowercase.)
        let small = c.to_lowercase().next().filter(|s| *s != c)?;
        let plain = if small.is_ascii_alphabetic() { small.to_string() } else { listed(small)? };
        Some(plain.to_uppercase())
    })
}

/// Something about a name to look at before sewing it. The file is
/// written all the same.
#[derive(Clone, Debug, PartialEq)]
pub enum Warning {
    /// The design with this name is wider (or taller) than the hoop's
    /// sewing field: (design, hoop), mm.
    WiderThanHoop { width_mm: f64, hoop_mm: f64 },
    TallerThanHoop { height_mm: f64, hoop_mm: f64 },
    /// Its smallest letters are this tall, under [`LEGIBLE_MM`].
    SmallLetters { mm: f64 },
    /// Characters the text's font hasn't got (set in another font, or as
    /// a box).
    MissingLetters(Vec<char>),
    /// Text on a path with room for only so much: this many characters
    /// don't fit and aren't sewn.
    LettersLeftOut(usize),
}

impl Warning {
    /// In a line, in English (the studio says it in its language).
    pub fn message(&self) -> String {
        match self {
            Warning::WiderThanHoop { width_mm, hoop_mm } => format!(
                "{width_mm:.0} mm wide, wider than the hoop ({hoop_mm:.0} mm)"
            ),
            Warning::TallerThanHoop { height_mm, hoop_mm } => format!(
                "{height_mm:.0} mm tall, taller than the hoop ({hoop_mm:.0} mm)"
            ),
            Warning::SmallLetters { mm } => format!(
                "letters {mm:.1} mm tall, under the {LEGIBLE_MM:.0} mm that reads well"
            ),
            Warning::LettersLeftOut(n) => format!(
                "{n} letter{} left out: the path is too short for the name",
                if *n == 1 { "" } else { "s" }
            ),
            Warning::MissingLetters(cs) => format!(
                "the font has no {}",
                cs.iter().map(|c| format!("\u{201c}{c}\u{201d}")).collect::<Vec<_>>().join(" ")
            ),
        }
    }
}

/// A name set in the design, measured.
#[derive(Clone, Debug, PartialEq)]
pub struct Fit {
    /// The name's text object, mm.
    pub text_w_mm: f64,
    pub text_h_mm: f64,
    /// The whole design with it, mm.
    pub width_mm: f64,
    pub height_mm: f64,
    pub warnings: Vec<Warning>,
}

impl Document {
    /// The text objects a name can be set in: one index for each lettering
    /// element (the first of its parts), in the design's order.
    pub fn text_objects(&self) -> Vec<usize> {
        let mut seen = std::collections::HashSet::new();
        (0..self.shapes.len())
            .filter(|&i| self.is_lettering(i) && seen.insert(self.shapes[i].id.clone()))
            .collect()
    }

    /// All the parts (fill, outline) of the element shape `index` is one of.
    fn parts_of(&self, index: usize) -> Vec<usize> {
        let Some(id) = self.shapes.get(index).map(|s| s.id.clone()) else {
            return Vec::new();
        };
        (0..self.shapes.len())
            .filter(|&i| self.shapes[i].id == id)
            .collect()
    }

    /// A copy of this document with `name` set in text object `index`, in
    /// its font, height and every other setting. It's centered across
    /// where the text was (on its baseline, so names with and without
    /// descenders line up; centered up and down too if it has a different
    /// number of lines). Text on an arc or a path stays where those put
    /// it. Returns the copy and the text's index in it.
    pub fn with_name(&self, index: usize, name: &str) -> Result<(Document, usize)> {
        let spec = self
            .lettering(index)
            .ok_or_else(|| anyhow!("object {index} isn't text"))?;
        if name.trim().is_empty() {
            bail!("the name is empty");
        }
        let before = svg::shapes_bounds(&self.parts_of(index).iter().map(|&i| self.shapes[i].clone()).collect::<Vec<_>>());
        let uid = self.shapes[index].uid;
        let id = self.shapes[index].id.clone();
        let mut doc = self.clone();
        let mut new = spec.clone();
        new.text = name.to_string();
        // (Kerning and per-letter cut overrides set on the original's letters are theirs.)
        new.kern.clear();
        doc.shapes[index].params.letters = None;
        doc.set_lettering(index, &new)?;
        let find = |d: &Document| {
            d.shapes
                .iter()
                .position(|s| s.uid == uid)
                .or_else(|| d.shapes.iter().position(|s| s.id == id))
        };
        let at = find(&doc).ok_or_else(|| anyhow!("the font set nothing for \u{201c}{name}\u{201d}"))?;
        if spec.path.is_none() && spec.arc_mm == 0.0 && !before.is_empty() {
            let parts = doc.parts_of(at);
            let after = svg::shapes_bounds(&parts.iter().map(|&i| doc.shapes[i].clone()).collect::<Vec<_>>());
            if !after.is_empty() {
                let dx = before.center().x - after.center().x;
                let dy = if new.lines().len() != spec.lines().len() {
                    before.center().y - after.center().y
                } else {
                    0.0
                };
                if dx.abs() > 0.05 || dy.abs() > 0.05 {
                    doc.transform(&parts, crate::geom::translation(P::new(dx, dy)))?;
                }
            }
        }
        let at = find(&doc).ok_or_else(|| anyhow!("the text went missing"))?;
        Ok((doc, at))
    }

    /// How text object `index` and the design measure, and what to look
    /// at: wider or taller than a `hoop_mm` hoop, letters under
    /// [`LEGIBLE_MM`], characters the font hasn't got.
    pub fn name_fit(&self, index: usize, hoop_mm: (f64, f64)) -> Fit {
        let parts = self.parts_of(index);
        let text: Vec<svg::Shape> = parts.iter().map(|&i| self.shapes[i].clone()).collect();
        let tb = svg::shapes_bounds(&text);
        let sewn: Vec<svg::Shape> = self
            .shapes
            .iter()
            .filter(|s| s.params.kind != Some(Kind::Skip) && !s.params.hidden())
            .cloned()
            .collect();
        let all = svg::shapes_bounds(&sewn);
        let mm = |b: &Bounds| {
            if b.is_empty() { (0.0, 0.0) } else { (b.width() / 10.0, b.height() / 10.0) }
        };
        let (text_w_mm, text_h_mm) = mm(&tb);
        let (width_mm, height_mm) = mm(&all);
        let mut warnings = Vec::new();
        // (A hair over is the outline's rounding, not a design too big.)
        if width_mm > hoop_mm.0 + 0.05 {
            warnings.push(Warning::WiderThanHoop { width_mm, hoop_mm: hoop_mm.0 });
        }
        if height_mm > hoop_mm.1 + 0.05 {
            warnings.push(Warning::TallerThanHoop { height_mm, hoop_mm: hoop_mm.1 });
        }
        if let Some(least) = smallest_letter_mm(&text)
            && least < LEGIBLE_MM - 0.05
        {
            warnings.push(Warning::SmallLetters { mm: least });
        }
        if let Some(spec) = self.lettering(index) {
            // Text on a path or arc has a finite length it can run out of.
            if spec.path.is_some() || spec.arc_mm.abs() >= 0.5 {
                let drawn: std::collections::HashSet<usize> =
                    self.glyph_boxes(index).into_iter().flat_map(|b| b.chars).collect();
                let left = spec
                    .text
                    .chars()
                    .enumerate()
                    .filter(|(k, c)| !c.is_whitespace() && !drawn.contains(k))
                    .count();
                if left > 0 {
                    warnings.push(Warning::LettersLeftOut(left));
                }
            }
            let lacks = svg::font_lacks(&spec.font, &spec.case.apply(&spec.text));
            if !lacks.is_empty() {
                warnings.push(Warning::MissingLetters(lacks));
            }
        }
        Fit { text_w_mm, text_h_mm, width_mm, height_mm, warnings }
    }
}

/// How tall the smallest letter of a text's outlines is, mm: each letter
/// a piece of outline (with the pieces above or below it, as an i's dot,
/// an accent, counted in), punctuation and dots left out (anything under
/// a third of the tallest letter's height).
pub(super) fn smallest_letter_mm(text: &[svg::Shape]) -> Option<f64> {
    let mut boxes: Vec<Bounds> = Vec::new();
    for s in text {
        match &s.geometry {
            Geometry::Fill { rings, rule } => {
                for comp in crate::stitch::satin::components(rings, *rule) {
                    let mut b = Bounds::empty();
                    comp.iter().flatten().for_each(|&p| b.add(p));
                    boxes.push(b);
                }
            }
            Geometry::Stroke { lines, .. } => {
                for (l, _) in lines {
                    let mut b = Bounds::empty();
                    l.iter().for_each(|&p| b.add(p));
                    boxes.push(b);
                }
            }
        }
    }
    boxes.retain(|b| !b.is_empty());
    // A letter's pieces: those that mostly overlap across (an i and its
    // dot, a single-line E's strokes).
    let mut letters: Vec<Bounds> = Vec::new();
    boxes.sort_by(|a, b| a.min.x.total_cmp(&b.min.x));
    for b in boxes {
        let same = letters.iter_mut().find(|l| {
            let over = l.max.x.min(b.max.x) - l.min.x.max(b.min.x);
            over > 0.5 * l.width().min(b.width()).max(1.0)
        });
        match same {
            Some(l) => {
                l.add(b.min);
                l.add(b.max);
            }
            None => letters.push(b),
        }
    }
    let tallest = letters.iter().map(Bounds::height).fold(0.0, f64::max);
    letters
        .iter()
        .map(Bounds::height)
        .filter(|&h| h >= tallest / 3.0)
        .reduce(f64::min)
        .map(|h| h / 10.0)
}

/// What became of one name.
#[derive(Clone, Debug)]
pub struct Outcome {
    pub name: String,
    /// The machine file written, and the worksheet if one was.
    pub files: Vec<PathBuf>,
    pub stitches: usize,
    pub fit: Option<Fit>,
    /// Its file (or worksheet) was there already, and was replaced.
    pub replaced: bool,
    /// What went wrong, if the file wasn't written.
    pub error: Option<String>,
}

/// How a list of names is written out.
#[derive(Clone, Debug)]
pub struct Batch {
    /// The text object each name is set in.
    pub text: usize,
    /// A machine format's extension (`pes`, `dst`, …).
    pub format: String,
    /// The folder the files go in.
    pub folder: PathBuf,
    /// The hoop's sewing field, mm.
    pub hoop_mm: (f64, f64),
    /// A worksheet beside each file, from this (its title and object names
    /// are each name's own).
    pub worksheet: Option<crate::formats::worksheet::WorksheetInfo>,
}

/// Run `each` over `0..n` on all the cores, `done` told of every result
/// as it comes (from the thread that made it), until `stop` is set.
/// Results come back in order.
pub(super) fn spread<T: Send>(
    n: usize,
    stop: &AtomicBool,
    each: impl Fn(usize, &mut PlanCache) -> T + Sync,
    done: &(dyn Fn(usize, &T) + Sync),
) -> Vec<Option<T>> {
    let next = AtomicUsize::new(0);
    let out: Mutex<Vec<Option<T>>> = Mutex::new((0..n).map(|_| None).collect());
    let workers = std::thread::available_parallelism()
        .map_or(2, |k| k.get())
        .clamp(1, 8)
        .min(n.max(1));
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                let mut cache = PlanCache::default();
                loop {
                    if stop.load(Ordering::Relaxed) {
                        return;
                    }
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    if i >= n {
                        return;
                    }
                    let r = each(i, &mut cache);
                    done(i, &r);
                    if let Ok(mut o) = out.lock() {
                        o[i] = Some(r);
                    }
                }
            });
        }
    });
    out.into_inner().unwrap_or_default()
}

/// Set each name and measure it (no stitches planned: quick, for the list
/// before anything's written). `None` for a name that couldn't be set.
pub fn fit_names(
    doc: &Document,
    text: usize,
    names: &[String],
    hoop_mm: (f64, f64),
    stop: &AtomicBool,
    done: &(dyn Fn(usize, &Result<Fit, String>) + Sync),
) -> Vec<Option<Result<Fit, String>>> {
    spread(
        names.len(),
        stop,
        |i, _| {
            crate::design::caught(|| {
                doc.with_name(text, &names[i])
                    .map(|(d, at)| d.name_fit(at, hoop_mm))
                    .map_err(|e| format!("{e:#}"))
            })
            .unwrap_or_else(|e| Err(panic_message(&e)))
        },
        done,
    )
}

/// The stitches of the design with `name` in text object `text`.
pub fn plan_name(doc: &Document, text: usize, name: &str) -> Result<Design> {
    let (d, _) = doc.with_name(text, name)?;
    Ok(crate::design::plan(name, &d.shapes, &d.plan_options()))
}

/// Write one machine file (and worksheet) for each name into the batch's
/// folder, named after the name (see [`file_stems`]). `done` hears of each
/// as it's finished, from whichever thread did it; `stop` ends it early
/// (names not started yet come back `None`).
pub fn export_names(
    doc: &Document,
    names: &[String],
    batch: &Batch,
    stop: &AtomicBool,
    done: &(dyn Fn(usize, &Outcome) + Sync),
) -> Vec<Option<Outcome>> {
    let stems = file_stems(names);
    let opts = doc.settings.export_options();
    let one = |i: usize, cache: &mut PlanCache| -> Outcome {
        let name = &names[i];
        let mut out = Outcome {
            name: name.clone(),
            files: Vec::new(),
            stitches: 0,
            fit: None,
            replaced: false,
            error: None,
        };
        let r = crate::design::caught(|| -> Result<()> {
            let (d, at) = doc.with_name(batch.text, name)?;
            out.fit = Some(d.name_fit(at, batch.hoop_mm));
            let design = crate::design::plan_cached(name, &d.shapes, &d.plan_options(), cache);
            if design.blocks.is_empty() {
                bail!("nothing to sew");
            }
            out.stitches = design.stitch_count();
            let [path, page] = [batch.format.as_str(), "html"].map(|ext| batch.folder.join(format!("{}.{ext}", stems[i])));
            let there = path.exists() || (batch.worksheet.is_some() && page.exists());
            out.files
                .extend(crate::formats::write_file_with(&design, &batch.format, &opts, &path)?);
            if let Some(info) = &batch.worksheet {
                let mut info = info.clone();
                info.title = name.replace('\n', " ");
                info.names = d.object_names();
                crate::safe_write::write(&page, crate::formats::worksheet::html(&design, &info)?.as_bytes())?;
                out.files.push(page);
            }
            out.replaced = there;
            Ok(())
        });
        match r {
            Ok(Ok(())) => {}
            Ok(Err(e)) => out.error = Some(format!("{e:#}")),
            Err(e) => out.error = Some(panic_message(&e)),
        }
        out
    };
    spread(names.len(), stop, one, done)
}

pub(super) fn panic_message(e: &Box<dyn std::any::Any + Send>) -> String {
    e.downcast_ref::<String>()
        .cloned()
        .or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string()))
        .unwrap_or_else(|| "internal error".into())
}

/// The name that takes the most room across: the one to preview. (By its
/// characters, weighed roughly by how wide letters are: m and W wide,
/// i and l narrow; the fit says how wide it really is.)
pub fn widest_guess(names: &[String]) -> Option<usize> {
    let weight = |c: char| match c {
        'i' | 'l' | 'j' | 'I' | '.' | ',' | '\'' | '!' | '|' => 0.4,
        'f' | 't' | 'r' | ' ' => 0.6,
        'm' | 'w' | 'M' | 'W' => 1.5,
        c if c.is_uppercase() => 1.2,
        _ => 1.0,
    };
    let width = |n: &String| {
        n.lines()
            .map(|l| l.chars().map(weight).sum::<f64>())
            .fold(0.0, f64::max)
    };
    (0..names.len()).max_by(|&a, &b| width(&names[a]).total_cmp(&width(&names[b])))
}

/// Whether `dir` is a folder that can be written to (made if it isn't
/// there yet).
pub fn ready_folder(dir: &Path) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    if !dir.is_dir() {
        bail!("{} isn't a folder", dir.display());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::TextSpec;

    #[test]
    fn a_pasted_list_is_a_name_a_line() {
        let names = read_names("Emma\n\n  Olivia  \r\nSmith, John\nEmma\n");
        assert_eq!(names, ["Emma", "Olivia", "Smith, John"]);
    }

    /// A letter whose lowercase is longer or shorter than it (İ, ẞ) before
    /// the key doesn't move where the name is read from.
    #[test]
    fn a_personalisation_is_read_whole_after_letters_that_change_length_in_lowercase() {
        assert_eq!(personalisation_in("Renk:İpek,Personalization:Émma").as_deref(), Some("Émma"));
        assert_eq!(personalisation_in("Stoff:GROẞ,PERSONALISATION:Emma").as_deref(), Some("Emma"));
    }

    #[test]
    fn an_etsy_export_gives_its_personalisations() {
        // Etsy's sold order items: the personalisation in Variations.
        let csv = "\u{feff}Sale Date,Item Name,Buyer,Quantity,Variations,Order ID\n\
            12/01/26,Name Patch,ann,1,\"Thread:Pink,Personalization:Emma Rose\",1\n\
            12/01/26,Name Patch,bob,2,Personalization:Leo,2\n\
            12/02/26,Name Patch,cy,1,\"Personalization:Mia, Jr.,Size:Large\",3\n\
            12/02/26,Name Patch,di,1,Personalization:Not requested on this item.,4\n\
            12/02/26,Name Patch,ed,1,\"Personalization:Ada\nLovelace\",5\n";
        assert_eq!(
            read_names(csv),
            ["Emma Rose", "Leo", "Mia, Jr.", "Ada\nLovelace"]
        );
        // A column of its own, by either spelling.
        let csv = "Order,Personalisation,Qty\n1,Zoë,1\n2,\"Max \"\"M\"\"\",1\n";
        assert_eq!(read_names(csv), ["Zoë", "Max \"M\""]);
        let csv = "Name,Order\nAva,1\nNoah,2";
        assert_eq!(read_names(csv), ["Ava", "Noah"]);
    }

    #[test]
    fn file_names_are_what_brother_machines_list() {
        assert_eq!(file_stem("Emma Rose"), "Emma_Rose");
        assert_eq!(file_stem("Zoë-Ann O'Brien"), "Zoe-Ann_OBrien");
        assert_eq!(file_stem("  Ada\nLovelace "), "Ada_Lovelace");
        assert_eq!(file_stem("Jürgen Groß"), "Jurgen_Gross");
        assert_eq!(file_stem("Nguyễn Thị Hường"), "Nguyen_Thi_Huong");
        assert_eq!(file_stem("ĐẶNG ƯỚC"), "DANG_UOC");
        assert_eq!(file_stem("İpek Ağaoğlu, Łukasz Æ"), "Ipek_Agaoglu_Lukasz_AE");
        assert_eq!(file_stem("Þór Åse Œ"), "Thor_Ase_OE");
        assert_eq!(file_stem(&"x".repeat(80)).len(), STEM_MOST);
        for s in ["a/b\\c:d*e?f\"g<h>i|j.k", "..", "李", "Анна Smith", "❤️"].map(file_stem) {
            assert!(
                s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'),
                "{s}"
            );
        }
        // Each file its own, whatever its case.
        let names: Vec<String> = ["Zoë", "Zoe", "zoe"].map(String::from).into();
        assert_eq!(file_stems(&names), ["Zoe", "Zoe_2", "zoe_3"]);
    }

    /// Names whose letters a file name can't all have are still told apart,
    /// from one list to the next too: each has a file name of its own, the
    /// same every time.
    #[test]
    fn names_in_other_scripts_have_files_of_their_own() {
        let long = "Happy birthday to the best aunt in the world, ";
        let names = [
            "Анна", "Мария", "Ελένη", "李", "王", "محمد", "Анна Smith", "Мария Smith", "❤", "★",
            &format!("{long}Ada"), &format!("{long}Bo"),
        ];
        let stems = names.map(file_stem);
        let mut own = stems.to_vec();
        own.sort();
        own.dedup();
        assert_eq!(own.len(), names.len(), "{stems:?}");
        assert!(stems.iter().all(|s| s.len() <= STEM_MOST), "{stems:?}");
        assert!(stems[0].starts_with("name_") && stems[6].starts_with("Smith_"), "{stems:?}");
        // In another order, or alone, each has the same one.
        let turned: Vec<String> = names.iter().rev().map(|n| n.to_string()).collect();
        assert_eq!(file_stems(&turned), stems.iter().rev().cloned().collect::<Vec<_>>());
    }

    /// A design with a name on it: `size` mm letters at (x, y) mm, and a
    /// square beside it.
    fn badge(text: &str, size: f64, at: (f64, f64)) -> (Document, usize) {
        badge_aligned(text, size, at, crate::document::Align::Center)
    }

    fn badge_aligned(
        text: &str,
        size: f64,
        at: (f64, f64),
        align: crate::document::Align,
    ) -> (Document, usize) {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100"><rect id="patch" x="40" y="70" width="20" height="10" fill="#cc3333"/></svg>"##;
        let mut d = Document::from_svg(svg, "badge", None).unwrap();
        let spec = TextSpec {
            text: text.into(),
            font: "Bebas Neue".into(),
            size_mm: size,
            align,
            ..TextSpec::default()
        };
        let i = d.add_lettering(&spec, at).unwrap();
        (d, i)
    }

    fn center_x(d: &Document, i: usize) -> f64 {
        svg::shapes_bounds(&d.parts_of(i).iter().map(|&k| d.shapes[k].clone()).collect::<Vec<_>>())
            .center()
            .x
    }

    #[test]
    fn a_name_takes_the_texts_place_and_settings() {
        let (d, i) = badge("NAME", 10.0, (5.0, -10.0));
        let spec = d.lettering(i).unwrap();
        let was = center_x(&d, i);
        for name in ["AL", "MAXIMILIANA", "Jo"] {
            let (n, at) = d.with_name(i, name).unwrap();
            let got = n.lettering(at).unwrap();
            assert_eq!(got.text, name);
            assert_eq!(
                (got.font.as_str(), got.size_mm, got.kind, got.color),
                (spec.font.as_str(), spec.size_mm, spec.kind, spec.color)
            );
            assert!((center_x(&n, at) - was).abs() < 1.0, "{name} moved across");
            // The rest of the design is as it was; the original untouched.
            assert_eq!(n.shapes.len(), d.shapes.len());
            assert_eq!(d.lettering(i).unwrap().text, "NAME");
        }
        // Not a text.
        let patch = (0..d.shapes.len()).find(|&k| !d.is_lettering(k)).unwrap();
        assert!(d.with_name(patch, "X").is_err());
        assert!(d.with_name(i, "  ").is_err());
        assert_eq!(d.text_objects(), [i]);
        // Set flush left or right, a name is centered where the text was
        // all the same, and stays on its baseline.
        for align in [crate::document::Align::Left, crate::document::Align::Right] {
            let (d, i) = badge_aligned("NAME", 10.0, (5.0, -10.0), align);
            let was = center_x(&d, i);
            let (n, at) = d.with_name(i, "MAXIMILIANA").unwrap();
            assert!((center_x(&n, at) - was).abs() < 1.0, "{align:?}");
            let bottom = |d: &Document, i: usize| {
                svg::shapes_bounds(&d.parts_of(i).iter().map(|&k| d.shapes[k].clone()).collect::<Vec<_>>()).max.y
            };
            assert!((bottom(&n, at) - bottom(&d, i)).abs() < 1.0, "{align:?}");
        }
    }

    #[test]
    fn a_name_too_wide_or_too_small_is_warned_of() {
        let hoop = (100.0, 100.0);
        let (d, i) = badge("NAME", 10.0, (0.0, -10.0));
        let fit = |name: &str| {
            let (n, at) = d.with_name(i, name).unwrap();
            n.name_fit(at, hoop)
        };
        let ok = fit("EMMA");
        assert!(ok.warnings.is_empty(), "{:?}", ok.warnings);
        assert!(ok.text_w_mm > 10.0 && ok.text_h_mm > 9.0, "{ok:?}");
        let wide = fit("BARTHOLOMEW-ALEXANDER MONTGOMERY");
        assert!(
            matches!(wide.warnings[..], [Warning::WiderThanHoop { hoop_mm, .. }] if hoop_mm == 100.0),
            "{:?}",
            wide.warnings
        );
        assert!(wide.warnings[0].message().contains("wider than the hoop"));
        // Letters 4 mm tall: under the 5 mm that reads.
        let (small, j) = badge("NAME", 4.0, (0.0, -10.0));
        let (n, at) = small.with_name(j, "LILY").unwrap();
        let w = n.name_fit(at, hoop).warnings;
        assert!(
            matches!(w[..], [Warning::SmallLetters { mm }] if (3.5..4.6).contains(&mm)),
            "{w:?}"
        );
        // A full stop isn't a letter too small to read.
        let fine = fit("J.R.");
        assert!(fine.warnings.is_empty(), "{:?}", fine.warnings);
    }

    #[test]
    fn a_name_too_long_for_its_path_is_warned_of() {
        // Text on a 60 mm line, from its middle on.
        let mut d = Document::empty();
        let spec = TextSpec {
            text: "NAME".into(),
            font: "Bebas Neue".into(),
            size_mm: 8.0,
            path: Some(crate::bezier::line(P::new(-300.0, 0.0), P::new(300.0, 0.0))),
            path_offset: 0.5,
            align: crate::document::Align::Left,
            ..TextSpec::default()
        };
        let i = d.add_lettering(&spec, (0.0, 0.0)).unwrap();
        let fit = |name: &str| {
            let (n, at) = d.with_name(i, name).unwrap();
            n.name_fit(at, (100.0, 100.0)).warnings
        };
        assert!(fit("ZOE").is_empty(), "{:?}", fit("ZOE"));
        let w = fit("MAXIMILIANA THEODORA");
        assert!(
            matches!(w[..], [Warning::LettersLeftOut(n)] if (5..19).contains(&n)),
            "{w:?}"
        );
    }

    #[test]
    fn every_name_gets_its_own_file_and_problems_dont_stop_the_rest() {
        let (d, i) = badge("NAME", 10.0, (0.0, -10.0));
        let dir = std::env::temp_dir().join(format!("zigzag-names-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        ready_folder(&dir).unwrap();
        let names: Vec<String> = ["Ava", "Zoë", "BARTHOLOMEW-ALEXANDER MONTGOMERY"].map(String::from).into();
        let batch = Batch {
            text: i,
            format: "pes".into(),
            folder: dir.clone(),
            hoop_mm: (100.0, 100.0),
            worksheet: Some(Default::default()),
        };
        let heard = AtomicUsize::new(0);
        let out = export_names(&d, &names, &batch, &AtomicBool::new(false), &|_, _| {
            heard.fetch_add(1, Ordering::Relaxed);
        });
        assert_eq!(heard.load(Ordering::Relaxed), 3);
        let out: Vec<Outcome> = out.into_iter().map(Option::unwrap).collect();
        for (o, stem) in out.iter().zip(["Ava", "Zoe", "BARTHOLOMEW-ALEXANDER_MONTGOMERY"]) {
            assert!(o.error.is_none(), "{o:?}");
            assert!(o.stitches > 100);
            assert_eq!(o.files, [dir.join(format!("{stem}.pes")), dir.join(format!("{stem}.html"))]);
            assert!(o.files.iter().all(|f| f.is_file()));
        }
        // The wide one is written, with its warning.
        assert!(matches!(out[2].fit.as_ref().unwrap().warnings[..], [Warning::WiderThanHoop { .. }]));
        // Each file is its name's: the long name sews more.
        let size = |f: &Path| std::fs::metadata(f).unwrap().len();
        assert!(out[2].stitches > out[0].stitches);
        assert!(size(&out[2].files[0]) > size(&out[0].files[0]));
        // Exported again, each says it replaced the one before.
        assert!(out.iter().all(|o| !o.replaced));
        let again = export_names(&d, &names[..1], &batch, &AtomicBool::new(false), &|_, _| {});
        assert!(again[0].as_ref().unwrap().replaced);
        // Stopped before it starts: nothing written.
        let out = export_names(&d, &names, &batch, &AtomicBool::new(true), &|_, _| {});
        assert!(out.iter().all(Option::is_none));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_longest_name_is_the_one_previewed() {
        let names: Vec<String> = ["Lili", "Mom", "William", "Iiiiiiii"].map(String::from).into();
        assert_eq!(widest_guess(&names), Some(2));
        assert_eq!(widest_guess(&[]), None);
    }

    #[test]
    fn tsv_bare_cr_windows_reserved_and_multiline_arc_warning() {
        // TSV delimiter auto-detected and header skipped.
        assert_eq!(read_names("Name\tTeam\nAlice\tRed\nBob\tBlue"), vec!["Alice", "Bob"]);
        // Bare CR line endings split both plain text and CSV.
        assert_eq!(read_names("Alice\rBob\rCara"), vec!["Alice", "Bob", "Cara"]);
        assert_eq!(read_names("Name,Number\rAlice,1\rBob,2"), vec!["Alice", "Bob"]);
        // Windows reserved device names are sanitized.
        let stems = file_stems(&["CON".into(), "aux".into(), "LPT1".into(), "Alice".into()]);
        assert_eq!(stems[0], "CON_");
        assert_eq!(stems[1], "aux_");
        assert_eq!(stems[2], "LPT1_");
        assert_eq!(stems[3], "Alice");
        // A long name overflowing an arc emits LettersLeftOut warning.
        let mut d = Document::empty();
        let spec = TextSpec {
            text: "NAME".into(),
            font: "Bebas Neue".into(),
            size_mm: 8.0,
            arc_mm: 15.0,
            ..TextSpec::default()
        };
        let i = d.add_lettering(&spec, (0.0, 0.0)).unwrap();
        let (n, at) = d.with_name(i, "MAXIMILIANA THEODORA").unwrap();
        let fit = n.name_fit(at, (100.0, 100.0));
        assert!(
            fit.warnings.iter().any(|w| matches!(w, Warning::LettersLeftOut(k) if *k > 0)),
            "{:?}",
            fit.warnings
        );
    }
}

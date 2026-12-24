//! An editable embroidery document backed by its SVG text.
//!
//! The SVG stays the source of truth: every drawable element gets a stable id,
//! and stitch settings, thread colors and sewing order are saved back *into
//! those ids* (which Illustrator shows as layer/object names), so a file can
//! go Illustrator → ZigZag → Illustrator → ZigZag without losing
//! anything. Document-wide settings live in a `data-zigzag` attribute on
//! the root `<svg>`. Everything else in the file is preserved byte for byte.

use crate::formats::Lock;
use crate::geom::P;
use crate::params::{Fabric, Kind, Params};
use crate::svg::{self, Geometry, PX_TO_UNITS, Part, Shape};
use anyhow::{Context, Result, anyhow, bail};

mod applique;
mod around;
mod bucket;
mod build;
mod carry;
mod cleanup;
mod columns;
mod cut;
mod edit;
mod effects;
mod glyphs;
mod groups;
pub mod lettering;
mod merge;
mod pathfinder;
mod paths;
pub mod patterns;
mod guides;
pub use guides::Guide;
pub mod personalise;
pub mod sizes;
pub mod references;
mod satin_guides;
mod simplify;
mod stitch_trace;
mod stitches;
mod traces;
pub use traces::SavedTrace;
mod uses;
pub use stitch_trace::{Apart, CELL as TRACE_CELL, Doubt, Needle, Picture, Reading, SeenText, SewnAs, SewnText, StitchReader, StitchTrace, TextReader, TextReaders, TracedRun, TracedText, differing_cells};
pub use stitches::NoStitchEdit;
pub use applique::Sewn;
pub use around::{Around, grown};
pub use build::Face;
pub use bucket::enclosed;
pub use cleanup::{CleanUp, CleanUpReport};
pub use cut::Erased;
pub use edit::Fragment;
pub use effects::{Across, EffectTarget, effect_bounds};
pub use glyphs::{Carets, GlyphBox};
pub use lettering::{Align, Case, TextSpec, default_font, font_families, has_type_tokens};
pub use merge::MergeProblem;
pub use pathfinder::Pathfinder;
pub use paths::{RadialShape, RowShape};
pub use simplify::{SimplifyDesign, SimplifyReport, Unite};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// IDs taken during one expansion, save or paste. Since nothing is
/// released during the pass, each suffix only needs to be tried once.
#[derive(Default)]
struct CopyIds {
    used: HashSet<String>,
    next: HashMap<String, usize>,
}

impl CopyIds {
    fn fresh(&mut self, base: &str) -> String {
        let next = self.next.entry(base.to_string()).or_insert(2);
        loop {
            let id = format!("{base}_#{next}");
            *next += 1;
            if self.used.insert(id.clone()) {
                return id;
            }
        }
    }
}

/// The attribute on an element an agent made: the prompt it was made for.
pub const PROMPT_ATTR: &str = "data-zigzag-prompt";

/// Root `<svg>` attribute that holds the document-wide settings.
pub const SETTINGS_ATTR: &str = "data-zigzag";
/// The same attribute as written before the app was renamed; still read, and
/// renamed to [`SETTINGS_ATTR`] on the next save.
pub const OLD_SETTINGS_ATTR: &str = "data-threadline";

/// Elements that draw something and therefore carry stitch settings.
const DRAWABLE: [&str; 8] = [
    "path", "rect", "circle", "ellipse", "line", "polyline", "polygon", "text",
];
/// Containers whose contents aren't drawn directly.
const NON_RENDERED: [&str; 7] = [
    "defs", "symbol", "clipPath", "mask", "pattern", "marker", "metadata",
];

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub fabric: String,
    pub remove_overlaps: bool,
    pub hat_order: bool,
    /// Sew each thread in as few blocks as what's on top of what allows
    /// (see `design::PlanOptions::group_colors`); off, exactly as listed.
    pub group_colors: bool,
    /// The hoop's sewing field, width and height in mm: one of the editor's
    /// standard hoops or any other size.
    pub hoop: (f64, f64),
    /// Named third-party hoop preset chosen by the user (e.g. a Mighty Hoop
    /// id), kept as a label so custom hoops of the same size aren't
    /// mislabeled.
    pub hoop_preset: Option<String>,
    /// The hoop's shape, where it's been chosen; what a hoop of this size
    /// and machine usually is, where not (see [`Settings::hoop`]). Set with
    /// the size, by [`Settings::set_hoop`].
    pub hoop_shape: Option<crate::hoop::HoopShape>,
    /// Sew across gaps between objects up to this long (mm) with running
    /// stitches instead of cutting the thread (0: always cut).
    pub connect_mm: f64,
    /// Sew across gaps up to this long (mm) where the thread is close in
    /// color to what it crosses, and less far the more it would stand out
    /// (0: off). See [`crate::design::PlanOptions::blend`].
    pub blend_mm: f64,
    /// Where the thread can't get from one part of an object to the next
    /// out of sight, sew it over the fill already there instead of
    /// cutting it (fewer cuts; the running stitch shows on top).
    pub over_sewn: bool,
    /// The fabric's color, for previewing the stitches on it.
    pub cloth: [u8; 3],
    /// The fabric the preview shows, in that color (none: plain color).
    /// Only a picture: `fabric` is what changes the stitches.
    pub cloth_look: Option<crate::cloth::Cloth>,
    /// The machine the design is set up for: the id of a profile
    /// ([`crate::machine::profile`]), kept as a label. What the machine
    /// decides (the hoop) is in the settings themselves, so a design reads
    /// the same where the profile isn't known.
    pub machine: Option<String>,
    /// No stitch shorter than this, mm: some machines drop the ones that
    /// are. Short stitches are merged into their neighbours, in the plan
    /// and in the files written.
    pub min_stitch_mm: f64,
    /// How fast the machine sews, in stitches a minute: what the
    /// stitch-out plays at, at 1×. The machine's, once one is chosen; none
    /// where it doesn't say (or the design is from before there was a
    /// speed): then the machine's, if it's known here, or [`DEFAULT_SPM`].
    pub spm: Option<f64>,
    /// The lock stitches where sewing starts and before the thread is cut.
    pub lock: Lock,
    /// Which chats with the studio's agent are this design's: a random id,
    /// given the first time it has one (the chats themselves are kept on
    /// the computer, not in the file). Says nothing about anyone.
    pub chats: Option<String>,
    /// The issues the person has said to leave alone in this design (see
    /// `checks::issue_key`): Issues doesn't list them, and neither Fix
    /// Issues nor an agent fixes them.
    pub ignored: Vec<String>,
    /// Non-sewing ruler guides in design units, relative to the hoop center.
    pub guides: Vec<Guide>,
    /// Named drawings available to every Pattern Fill in this document.
    pub patterns: Vec<patterns::Pattern>,
    pub gallery: patterns::Gallery,
}

/// `v` as it's kept in the settings attribute: no spaces or commas.
fn encode_ignored(v: &str) -> String {
    let mut out = String::new();
    for b in v.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~#:".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn decode_ignored(v: &str) -> Option<String> {
    let mut out = Vec::new();
    let b = v.as_bytes();
    let mut k = 0;
    while k < b.len() {
        if b[k] == b'%' {
            out.push(u8::from_str_radix(v.get(k + 1..k + 3)?, 16).ok()?);
            k += 3;
        } else {
            out.push(b[k]);
            k += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// Whether `v` can be a design's chats id (letters and digits, 1–32).
pub fn is_chats_id(v: &str) -> bool {
    (1..=32).contains(&v.len()) && v.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// The shortest stitch when a design doesn't say, mm: what a shop's
/// pre-flight check passes. Shorter ones fray and break the thread, or
/// put the needle back in its own hole; fill rows closer together than
/// this are sewn in passes so their turns aren't short. (Until 0.1.21 it
/// was 0.1 mm: a design saved then without its own is planned anew.)
pub const DEFAULT_MIN_STITCH_MM: f64 = 0.3;

/// How fast a machine sews when it doesn't say, stitches a minute: about
/// what a home embroidery machine's top speed is.
pub const DEFAULT_SPM: f64 = 800.0;

/// The sewing speeds a machine can have, stitches a minute.
pub const SPM: std::ops::RangeInclusive<f64> = 100.0..=2000.0;

/// The furthest a gap is ever sewn across for blending in (mm): a longer
/// run of stitches across the open pulls at the cloth whatever its color.
pub const BLEND_MM_MOST: f64 = 15.0;

/// The shortest stitches a design can ask for (mm).
pub const MIN_STITCH_MM: std::ops::RangeInclusive<f64> = 0.1..=1.0;

/// The hoop when a design doesn't say: 4×4 in.
pub const DEFAULT_HOOP: (f64, f64) = (100.0, 100.0);

/// The sides a hoop can have (mm).
pub const HOOP_SIDE_MM: std::ops::RangeInclusive<f64> = 10.0..=1000.0;

/// Files up to 0.1.2 named the hoop by its place in the editor's list of
/// three.
const OLD_HOOPS: [(f64, f64); 3] = [DEFAULT_HOOP, (70.0, 70.0), (130.0, 180.0)];

/// A hoop size as written in files and by agents: `130x180`, width by
/// height in mm. `None` if it isn't one or a side is out of range.
pub fn parse_hoop(v: &str) -> Option<(f64, f64)> {
    let (w, h) = v.trim().split_once(['x', 'X', '×'])?;
    let (w, h): (f64, f64) = (w.trim().parse().ok()?, h.trim().parse().ok()?);
    (HOOP_SIDE_MM.contains(&w) && HOOP_SIDE_MM.contains(&h)).then_some((w, h))
}

/// [`parse_hoop`]'s inverse.
pub fn format_hoop((w, h): (f64, f64)) -> String {
    format!(
        "{}x{}",
        crate::params::fmt_num(w),
        crate::params::fmt_num(h)
    )
}

/// The preview fabric color when a design doesn't say.
pub const DEFAULT_CLOTH: [u8; 3] = [236, 231, 220];

impl Default for Settings {
    fn default() -> Self {
        Settings {
            fabric: "standard".into(),
            remove_overlaps: true,
            hat_order: false,
            group_colors: true,
            hoop: DEFAULT_HOOP,
            hoop_preset: None,
            hoop_shape: None,
            connect_mm: 0.0,
            blend_mm: 0.0,
            over_sewn: false,
            cloth: DEFAULT_CLOTH,
            cloth_look: None,
            machine: None,
            min_stitch_mm: DEFAULT_MIN_STITCH_MM,
            spm: None,
            lock: Lock::default(),
            chats: None,
            ignored: Vec::new(),
            guides: Vec::new(),
            patterns: Vec::new(),
            gallery: patterns::Gallery::default(),
        }
    }
}

impl Settings {
    /// The document's hoop: its sewing field and that field's shape.
    pub fn hoop(&self) -> crate::hoop::Hoop {
        let shape = self.hoop_shape.unwrap_or_else(|| self.usual_shape());
        crate::hoop::Hoop::new(self.hoop.0, self.hoop.1, shape)
    }

    /// Put the design in `hoop`: another maker's, by its id, with `preset`.
    pub fn set_hoop(&mut self, hoop: crate::hoop::Hoop, preset: Option<&str>) {
        self.hoop = hoop.size();
        self.hoop_preset = preset.map(str::to_string);
        self.set_hoop_shape(hoop.shape);
    }

    /// The hoop's shape, kept only where it isn't the one a hoop of this
    /// size would have anyway: two designs in the same hoop are the same.
    pub fn set_hoop_shape(&mut self, shape: crate::hoop::HoopShape) {
        self.hoop_shape = Some(shape).filter(|&x| x != self.usual_shape());
    }

    /// In no machine: the hoop stays, shape and all.
    pub fn leave_machine(&mut self) {
        let shape = self.hoop().shape;
        self.machine = None;
        self.set_hoop_shape(shape);
    }

    /// The shape of a hoop the file says only the size of (all of them
    /// until 0.1.28): its maker's, or the built-in machine's of that size,
    /// else a plain rectangle.
    fn usual_shape(&self) -> crate::hoop::HoopShape {
        use crate::machine::{accessory, profile};
        let preset = || accessory::find(self.hoop_preset.as_deref()?)?.1.of_size(self.hoop);
        let machine = || {
            let id = self.machine.as_deref()?;
            let m = profile::builtin_hoops().iter().find(|m| m.id == id)?;
            m.hoops.iter().copied().find(|h| profile::same_hoop(h.size(), self.hoop))
        };
        preset().or_else(machine).map_or(crate::hoop::HoopShape::Rect, |h| h.shape)
    }

    fn parse(v: &str) -> Settings {
        let mut s = Settings::default();
        for tok in v.split_whitespace() {
            let Some((k, v)) = tok.split_once('=') else {
                continue;
            };
            match k {
                "fabric" if Fabric::by_id(v).is_some() => s.fabric = v.into(),
                "overlaps" => s.remove_overlaps = v == "1",
                "hat" => s.hat_order = v == "1",
                "group" => s.group_colors = v != "0",
                "hoop" => {
                    let old = || OLD_HOOPS.get(v.parse::<usize>().ok()?).copied();
                    s.hoop = parse_hoop(v).or_else(old).unwrap_or(DEFAULT_HOOP);
                }
                "hoop_preset" if crate::machine::profile::is_id(v) => {
                    s.hoop_preset = Some(v.into());
                }
                "hoop_shape" => s.hoop_shape = crate::hoop::HoopShape::parse(v),
                "connect" => s.connect_mm = v.parse().unwrap_or(0.0),
                "blend" => s.blend_mm = v.parse::<f64>().unwrap_or(0.0).clamp(0.0, BLEND_MM_MOST),
                "oversewn" => s.over_sewn = v == "1",
                "cloth" if v.len() == 6 => {
                    if let Ok(n) = u32::from_str_radix(v, 16) {
                        s.cloth = [(n >> 16) as u8, (n >> 8) as u8, n as u8];
                    }
                }
                "look" => s.cloth_look = crate::cloth::Cloth::by_name(v),
                "machine" if crate::machine::profile::is_id(v) => s.machine = Some(v.into()),
                "minst" => {
                    if let Some(m) = v.parse::<f64>().ok().filter(|m| m.is_finite()) {
                        s.min_stitch_mm = m.clamp(*MIN_STITCH_MM.start(), *MIN_STITCH_MM.end());
                    }
                }
                "spm" => {
                    if let Some(m) = v.parse::<f64>().ok().filter(|m| m.is_finite()) {
                        s.spm = Some(m.clamp(*SPM.start(), *SPM.end()));
                    }
                }
                "lock" => s.lock = Lock::parse(v).unwrap_or_default(),
                "chats" if is_chats_id(v) => s.chats = Some(v.into()),
                "gallery" => s.gallery = patterns::Gallery::parse(v),
                "pattern" => {
                    if let Some(pattern) = patterns::Pattern::parse(v)
                        && !s.patterns.iter().any(|p| p.id == pattern.id)
                    {
                        s.patterns.push(pattern);
                    }
                }
                "guides" => s.guides = v.split(';').filter_map(Guide::parse).collect(),
                "ignore" => s.ignored = v.split(',').filter_map(decode_ignored).filter(|k| !k.is_empty()).collect(),
                // (Until 0.1.21 a design kept how narrow a satin could be
                // before it was warned about: `narrowsatin=`. It's the
                // person's now, in Settings › Checks, and never changed a
                // stitch, so what a file says is passed over.)
                _ => {}
            }
        }
        s
    }
    fn format(&self) -> String {
        let mut s = format!(
            "fabric={} overlaps={} hat={} hoop={}",
            self.fabric,
            self.remove_overlaps as u8,
            self.hat_order as u8,
            format_hoop(self.hoop)
        );
        if let Some(p) = self
            .hoop_preset
            .as_deref()
            .filter(|p| crate::machine::profile::is_id(p))
        {
            s.push_str(&format!(" hoop_preset={p}"));
        }
        // (Only where the size, preset and machine don't say it already.)
        if let Some(shape) = self.hoop_shape.filter(|&x| x != self.usual_shape()) {
            s.push_str(&format!(" hoop_shape={}", shape.id()));
        }
        if !self.group_colors {
            s.push_str(" group=0");
        }
        if self.connect_mm > 0.0 {
            s.push_str(&format!(
                " connect={}",
                crate::params::fmt_num(self.connect_mm)
            ));
        }
        if self.blend_mm > 0.0 {
            s.push_str(&format!(" blend={}", crate::params::fmt_num(self.blend_mm)));
        }
        if self.over_sewn {
            s.push_str(" oversewn=1");
        }
        if self.cloth != DEFAULT_CLOTH {
            let [r, g, b] = self.cloth;
            s.push_str(&format!(" cloth={r:02x}{g:02x}{b:02x}"));
        }
        if let Some(look) = self.cloth_look {
            s.push_str(&format!(" look={}", look.name()));
        }
        if let Some(m) = self
            .machine
            .as_deref()
            .filter(|m| crate::machine::profile::is_id(m))
        {
            s.push_str(&format!(" machine={m}"));
        }
        if self.min_stitch_mm != DEFAULT_MIN_STITCH_MM {
            s.push_str(&format!(
                " minst={}",
                crate::params::fmt_num(self.min_stitch_mm)
            ));
        }
        if let Some(spm) = self.spm {
            s.push_str(&format!(" spm={}", crate::params::fmt_num(spm)));
        }
        if self.lock != Lock::default() {
            s.push_str(&format!(" lock={}", self.lock.format()));
        }
        if let Some(id) = self.chats.as_deref().filter(|v| is_chats_id(v)) {
            s.push_str(&format!(" chats={id}"));
        }
        if self.gallery != patterns::Gallery::default() {
            s.push_str(" gallery=");
            s.push_str(&self.gallery.encode());
        }
        for pattern in &self.patterns {
            s.push_str(" pattern=");
            s.push_str(&pattern.encode());
        }
        if !self.guides.is_empty() {
            let guides: Vec<_> = self.guides.iter().map(|g| {
                format!("{},{},{}", g.origin.x, g.origin.y, g.angle)
            }).collect();
            s.push_str(&format!(" guides={}", guides.join(";")));
        }
        if !self.ignored.is_empty() {
            let keys: Vec<String> = self.ignored.iter().map(|k| encode_ignored(k)).collect();
            s.push_str(&format!(" ignore={}", keys.join(",")));
        }
        s
    }

    /// Whether these settings plan the same stitches as `o`'s: all of them
    /// but the swatch library, guides, hoop preset label and which issues
    /// are ignored.
    pub fn same_for_plan(&self, o: &Settings) -> bool {
        // A preset is only a label when it doesn't change the sewing
        // field. Undo and redo use this comparison to refresh the checks.
        if self.hoop_preset != o.hoop_preset && self.hoop() != o.hoop() {
            return false;
        }
        if self.ignored == o.ignored
            && self.guides == o.guides
            && self.patterns == o.patterns
            && self.gallery == o.gallery
            && self.hoop_preset == o.hoop_preset
        {
            return self == o;
        }
        Settings {
            gallery: o.gallery.clone(),
            patterns: o.patterns.clone(),
            guides: o.guides.clone(),
            ignored: o.ignored.clone(),
            hoop_preset: o.hoop_preset.clone(),
            ..self.clone()
        } == *o
    }
    pub fn fabric(&self) -> Fabric {
        *Fabric::by_id(&self.fabric).unwrap_or(Fabric::standard())
    }
    /// What the machine file is written with.
    pub fn export_options(&self) -> crate::formats::ExportOptions {
        crate::formats::ExportOptions {
            lock: self.lock,
            // (The shortest there is, 0.1 mm, is what a file's whole
            // units give anyway: nothing more to merge.)
            min_stitch: if self.min_stitch_mm > *MIN_STITCH_MM.start() {
                self.min_stitch_mm * 10.0
            } else {
                0.0
            },
        }
    }
}

/// Where to put an SVG added to the document.
#[derive(Clone, Copy, Debug, Default)]
pub struct Placement {
    /// Center of the added artwork, mm from the hoop center (+y down). Default: hoop center.
    pub center_mm: Option<(f64, f64)>,
    /// Scale the artwork to this width / height (mm). If both, it fits inside both.
    pub width_mm: Option<f64>,
    pub height_mm: Option<f64>,
}

impl Placement {
    /// How much artwork `w` × `h` px is scaled by.
    fn scale(&self, w: f64, h: f64) -> f64 {
        let to = |mm: f64, px: f64| mm * 10.0 / PX_TO_UNITS / px.max(1e-9);
        match (self.width_mm, self.height_mm) {
            (Some(mw), Some(mh)) => to(mw, w).min(to(mh, h)),
            (Some(mw), None) => to(mw, w),
            (None, Some(mh)) => to(mh, h),
            (None, None) => 1.0,
        }
    }
}

/// What agents and the command line are told of a file opened with
/// [`Document::incomplete`] (the window says it in the person's language).
pub const INCOMPLETE_FILE: &str = "The file may be damaged or cut short: some stitches could be missing.";

/// What a file held when a document was read from it or written to it:
/// taken from those very bytes, so nothing written to it meanwhile is
/// mistaken for them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileContents {
    pub len: u64,
    pub sha256: String,
}

impl FileContents {
    pub fn of(bytes: &[u8]) -> FileContents {
        FileContents { len: bytes.len() as u64, sha256: crate::cloud::fonts::sha256_hex(bytes) }
    }
}

#[derive(Clone, Debug)]
pub struct Document {
    /// SVG source with a stable id on every drawable element.
    pub xml: String,
    /// Opaque image sources shared by document/undo clones.
    pub references: std::sync::Arc<[references::ReferenceSource]>,
    pub path: Option<PathBuf>,
    pub name: String,
    /// Subtracted from imported coordinates so the hoop center is (0, 0).
    pub offset: P,
    pub shapes: Vec<Shape>,
    pub settings: Settings,
    /// A machine file just opened: it names no hoop, and keeps its size,
    /// so the hoop is chosen to fit it as it opens (the app's machine's,
    /// which this file doesn't know). Cleared once chosen.
    pub hoop_to_fit: bool,
    /// The machine file last opened or placed here is damaged or cut short
    /// ([`crate::formats::read::StitchFile::incomplete`]), so stitches may
    /// be missing: whoever opened it says so.
    pub incomplete: bool,
    /// What `path` held when this was just opened from it or saved to it,
    /// for whoever did that to take note of ([`Option::take`]).
    pub file: Option<FileContents>,
    /// Parts removed from elements that still have another part.
    removed_parts: HashSet<(String, Part)>,
    next_uid: usize,
    next_group: usize,
    /// Ids of the lettering elements (`<text data-tl-lettering>`), found
    /// when the SVG is read, so asking whether an object is lettering
    /// doesn't parse the whole SVG.
    pub(crate) lettering_ids: HashSet<String>,
    /// Checked once at import, never by parsing SVG on every toolbar frame.
    radial_shapes: HashMap<String, RadialShape>,
    /// The prompts agents made elements for (by element id; see [`PROMPT_ATTR`]).
    prompts: HashMap<String, String>,
    /// The threads a machine file gave the objects opened from it (by
    /// element id; see [`crate::formats::read::THREAD_ATTR`]).
    originals: HashMap<String, crate::formats::read::OriginalThread>,
    /// Groups' names as they were given (`<g data-zigzag-name>`, by group id):
    /// an id keeps only the words that aren't stitch settings, so a placed
    /// "Fun Run 5k.pes" is id `Fun_5k` but still named "Fun Run 5k".
    group_names: HashMap<String, String>,
    pub(crate) traces: HashSet<String>,
    /// The SVG as usvg read it at the last import (outlines and transforms
    /// are read from it rather than parsing the SVG again). Shared by the
    /// document's copies (undo steps).
    tree: Option<std::sync::Arc<usvg::Tree>>,
    /// Per-element parsed usvg trees for lettering elements updated via the
    /// incremental live-typing path (cleared on full `import`).
    text_trees: HashMap<String, std::sync::Arc<usvg::Tree>>,
    /// The root's px → user transform, worked out once per revision.
    root_ts: RootTransform,
    /// Lettering settings read from the SVG (see [`Document::lettering`]),
    /// by element id, each for the revision (and the shape's color and
    /// stitch type) it was read at: the panel asks every frame.
    lettering_memo: lettering::SpecMemo,
    /// A name being given to an element (its id as it is now, and the
    /// words of the name), for the next [`Document::sync`] to write.
    renaming: Option<(String, Vec<String>)>,
    /// Changes whenever `xml` (and so the shapes read from it) does: a value
    /// never used before, so caches keyed by it can't mistake one version
    /// for another (an undone document keeps the revision it had).
    rev: u64,
    /// Imported stitch geometry; native image edits keep this revision.
    /// In-place params/colors/settings are compared separately by Studio.
    plan_rev: u64,
}

/// A root transform measured at a revision, shared by a document's copies.
type RootTransform = std::sync::Arc<std::sync::Mutex<Option<(u64, [f64; 6])>>>;

/// Where document revisions come from (unique across documents).
static NEXT_REV: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn next_rev() -> u64 {
    NEXT_REV.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

// Where the design's origin (the hoop's center) is from the drawing's own,
// "x y" in units: a design that isn't in the middle reopens where it was.
// (Early 0.1.23 files say "true": on ZigZag's own canvas, they're the same.
// Files with none are centered.)
const HOOP_ORIGIN: &str = "data-zigzag-hoop-origin";
const EMPTY_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="-50 -50 100 100">
</svg>
"#;

impl Document {
    /// A blank 100 × 100 mm document whose user units are millimetres, origin at the hoop center.
    pub fn empty() -> Document {
        let mut d =
            Document::from_svg(EMPTY_SVG, "untitled", None).expect("built-in template parses");
        // The hoop's center is the canvas's (0, 0), where the template's
        // viewBox puts it, so what's added on the hoop is saved where other
        // apps show it on the canvas too. (Not the px origin: that's the
        // viewBox's corner.)
        let ts = d.root_transform().expect("built-in template has a size");
        d.offset = P::new((ts[4] * PX_TO_UNITS).round(), (ts[5] * PX_TO_UNITS).round());
        d
    }

    /// Open an SVG, a machine file (PES/PEC/DST/EXP/JEF/VP3/ZHS/CSE) as manual stitches,
    /// or a raster logo (PNG/JPEG/…) traced into shapes. Machine files and
    /// images get no save path, so they're never overwritten with SVG.
    pub fn open(path: &Path) -> Result<Document> {
        let name = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if crate::formats::READABLE_FORMATS.contains(&ext.as_str()) {
            let bytes =
                std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
            let file = crate::formats::read::read_stitch_file_at(&bytes, path)?;
            file.check_vp3_import(&ext)?;
            let svg = crate::formats::read::import_svg(&file, &ext, None);
            let mut d = Document::from_svg(&svg, &name, None)?;
            // A file brought in is sewn as it came: its stitches aren't
            // merged to the usual shortest, only to what a file holds.
            d.settings.min_stitch_mm = *MIN_STITCH_MM.start();
            d.hoop_to_fit = true;
            d.incomplete = file.incomplete;
            return Ok(d);
        }
        if crate::trace::is_image(&ext) {
            // A raster logo is traced into shapes (default options); it gets
            // no save path, so the image is never overwritten with SVG.
            let bytes =
                std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
            let t = crate::trace::trace_bytes(&bytes, &crate::trace::TraceOptions::default())
                .with_context(|| format!("tracing {}", path.display()))?;
            return Document::from_svg(&t.svg, &name, None);
        }
        // Anything else is taken for an SVG; what isn't even text is a
        // kind of file ZigZag doesn't open (a PEN, say: written, not read).
        let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
        let file = FileContents::of(&bytes);
        let Ok(xml) = String::from_utf8(bytes) else {
            bail!(
                "{} isn't a file ZigZag can open: it opens SVG, images to trace, and {} machine files",
                path.file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                crate::formats::READABLE_FORMATS.join(", ")
            );
        };
        let mut d = Document::from_svg(&xml, &name, Some(path.to_path_buf()))?;
        d.file = Some(file);
        Ok(d)
    }

    /// Load SVG text, centering its artwork on the hoop: unless the file
    /// says where on the hoop it goes ([`HOOP_ORIGIN`]).
    pub fn from_svg(xml: &str, name: &str, path: Option<PathBuf>) -> Result<Document> {
        let (xml, references) = references::extract(xml)?;
        // (Each object an element of its own, that says all it says: see
        // `carry` and `uses`.)
        let xml = carry::entities_written_out(&xml).unwrap_or(xml);
        let xml = uses::written_out(&xml).unwrap_or(xml);
        let xml = lettering::families_quoted(&xml).unwrap_or(xml);
        let xml = lettering::kerning_in_place(&xml).unwrap_or(xml);
        let (xml, _) = prepare_ids(&xml, &mut 0)?;
        let settings = root_settings(&xml);
        // (What's added from here on is numbered after what's in the file.)
        let next_group = highest_numbered_id(&xml);
        let mut d = Document {
            xml,
            references,
            path,
            name: name.to_string(),
            offset: P::default(),
            shapes: Vec::new(),
            settings,
            removed_parts: HashSet::new(),
            next_uid: 0,
            next_group,
            lettering_ids: HashSet::new(),
            radial_shapes: HashMap::new(),
            prompts: HashMap::new(),
            originals: HashMap::new(),
            group_names: HashMap::new(),
            traces: HashSet::new(),
            tree: None,
            text_trees: HashMap::new(),
            root_ts: Default::default(),
            lettering_memo: Default::default(),
            renaming: None,
            rev: next_rev(),
            plan_rev: next_rev(),
            hoop_to_fit: false,
            incomplete: false,
            file: None,
        };
        d.import(&HashMap::new())?;
        let mut b = svg::shapes_bounds(&d.shapes);
        let mut on_hoop = false;
        if !d.traces.is_empty()
            || (b.is_empty() && !d.references.is_empty())
            || root_tag(&d.xml).is_some_and(|tag| tag.contains(HOOP_ORIGIN))
        {
            let xml = crate::svg::parse_xml(&d.xml)?;
            let root = xml.root_element();
            let from = root.attribute(HOOP_ORIGIN).and_then(|v| {
                let mut v = v.split_whitespace().map(|n| n.parse::<f64>().ok().filter(|n| n.is_finite()));
                Some(P::new(v.next()??, v.next()??))
            });
            // (Without a place of its own, a saved trace or reference still
            // keeps its position on a native hoop.)
            if from.is_some()
                || (hoop_canvas(root).is_some()
                    && (b.is_empty() || !d.traces.is_empty() || root.has_attribute(HOOP_ORIGIN)))
            {
                on_hoop = true;
                let ts = d.root_transform()?;
                d.offset = P::new((ts[4] * PX_TO_UNITS).round(), (ts[5] * PX_TO_UNITS).round())
                    + from.unwrap_or_default();
            } else if b.is_empty() {
                for image in d
                    .images()?
                    .into_iter()
                    .filter(|i| i.source.embedded_raster && !i.hidden)
                {
                    for p in image.corners {
                        b.add(p);
                    }
                }
            }
        }
        if !b.is_empty() {
            // On a whole 0.1 mm unit, so points on the machine's grid stay
            // on it (an opened stitch file exports unchanged).
            if !on_hoop {
                let c = b.center();
                d.offset = P::new(c.x.round(), c.y.round());
            }
            translate(&mut d.shapes, -d.offset);
        }
        d.adopt_foreign_lettering()?;
        Ok(d)
    }

    /// The document's revision: it changes whenever its SVG does.
    pub fn rev(&self) -> u64 {
        self.rev
    }

    /// Geometry revision, unaffected by native reference edits or serialization.
    pub fn plan_rev(&self) -> u64 {
        self.plan_rev
    }

    /// Object references kept by a tab (in particular, conversion review)
    /// can outlive an Undo. Never reissue an id from the abandoned history.
    pub fn reserve_uids_from(&mut self, other: &Self) {
        self.next_uid = self.next_uid.max(other.next_uid);
    }

    /// (Re)build `shapes` from `xml`, keeping uids for elements we already had.
    fn import(&mut self, old_uids: &HashMap<(String, Part), usize>) -> Result<()> {
        self.rev = next_rev();
        self.plan_rev = self.rev;
        // (Stitches edited by hand, as each element keeps them: the ones
        // read before are kept where the text hasn't changed, a long read.)
        let had: HashMap<(&str, Part), &std::sync::Arc<crate::edited::Stitches>> = self
            .shapes
            .iter()
            .filter_map(|s| Some(((s.id.as_str(), s.part), s.stitches.as_ref()?)))
            .collect();
        // (The lettering ids come from the same parse as the shapes.)
        // (And the prompts agents made elements for.)
        let lettering_ids = |doc: &roxmltree::Document| {
            let ids: HashSet<String> = doc
                .descendants()
                .filter(|n| {
                    n.is_element()
                        && (n.attribute("data-tl-lettering").is_some()
                            || (n.tag_name().name() == "text"
                                && n.attribute("id").is_some_and(lettering::has_type_tokens)))
                })
                .filter_map(|n| n.attribute("id").map(str::to_string))
                .collect();
            let prompts: HashMap<String, String> = doc
                .descendants()
                .filter_map(|n| {
                    Some((
                        n.attribute("id")?.to_string(),
                        n.attribute(PROMPT_ATTR)?.to_string(),
                    ))
                })
                .collect();
            let originals: HashMap<String, crate::formats::read::OriginalThread> = doc
                .descendants()
                .filter_map(|n| {
                    use crate::formats::read::{APPLIQUE_ATTR, OriginalThread, THREAD_ATTR, VP3_ATTR, Vp3Thread};
                    let mut t = OriginalThread::parse(n.attribute(THREAD_ATTR)?)?;
                    t.step = n.attribute(APPLIQUE_ATTR).and_then(crate::params::AppliqueStep::parse);
                    t.vp3 = n.attribute(VP3_ATTR).and_then(Vp3Thread::parse)
                        .filter(|v| Some(v.color()) == t.color);
                    if let Some(v) = &mut t.vp3 {
                        v.label.clone_from(&t.thread);
                    }
                    Some((n.attribute("id")?.to_string(), t))
                })
                .collect();
            let group_names: HashMap<String, String> = doc
                .descendants()
                .filter(|n| n.is_element() && n.tag_name().name() == "g")
                .filter_map(|n| {
                    let name = n.attribute(GROUP_NAME_ATTR)?.trim();
                    let id = n.attribute("id")?;
                    (!name.is_empty()).then(|| (id.to_string(), name.to_string()))
                })
                .collect();
            let mut stitches = HashMap::new();
            let mut radial = HashMap::new();
            for n in doc.descendants().filter(|n| n.is_element()) {
                if let Some(shape) = RadialShape::read(n) && let Some(id) = n.attribute("id") {
                    radial.insert(id.to_owned(), shape);
                }
                for (attr, part) in [
                    (crate::edited::ATTR, Part::Fill),
                    (crate::edited::STROKE_ATTR, Part::Stroke),
                ] {
                    let (Some(text), Some(id)) = (n.attribute(attr), n.attribute("id")) else {
                        continue;
                    };
                    let kept = match had.get(&(id, part)) {
                        Some(s) if s.text() == text => Some((*s).clone()),
                        _ => crate::edited::Stitches::parse(text),
                    };
                    if let Some(s) = kept {
                        stitches.insert((id.to_string(), part), s);
                    }
                }
            }
            ((ids, radial), (prompts, originals), group_names, stitches)
        };
        let (mut shapes, tree, found) =
            svg::load_with_tree_and(self.xml.as_bytes(), lettering_ids)?;
        let ((ids, radial), (prompts, originals), group_names, mut stitches) = found.unwrap_or_default();
        if !stitches.is_empty() {
            for s in &mut shapes {
                let kept = stitches.remove(&(s.id.clone(), s.part));
                // (Lettering in a BX font that's here has its letters'
                // stitches from the font: the ones kept with it are what
                // sews where the font isn't.)
                if s.stitches.is_none() {
                    s.stitches = kept;
                }
            }
        }
        self.lettering_ids = ids;
        self.radial_shapes = radial;
        self.prompts = prompts;
        self.originals = originals;
        self.group_names = group_names;
        // The geometry parser strips images, so resolve trace references
        // against the original XML, just as we do for photo frames.
        self.traces = traces::live_groups(&self.xml, &self.references)?;
        self.tree = Some(std::sync::Arc::new(tree));
        self.text_trees.clear();
        shapes.retain(|s| !self.removed_parts.contains(&(s.id.clone(), s.part)));
        for s in &mut shapes {
            s.uid = match old_uids.get(&(s.id.clone(), s.part)) {
                Some(&u) => u,
                None => {
                    self.next_uid += 1;
                    self.next_uid - 1
                }
            };
        }
        // (A photo's picture: the one its frame names.)
        let mut frames = if self.xml.contains(references::PHOTO) {
            references::photo_links(&self.xml, &self.references)?
        } else {
            HashMap::new()
        };
        for s in &mut shapes {
            let named = if s.part == Part::Fill { frames.remove(&s.id) } else { None };
            match named {
                Some(picture) => s.photo = picture,
                // A photo is a frame that names a picture. Anything else
                // that reads as one (artwork whose layer or group is
                // called "Photo") is sewn as it was before photos were
                // objects: as if its name said nothing.
                None if s.params.kind == Some(crate::params::Kind::Photo) => s.params.kind = None,
                None => {}
            }
        }
        translate(&mut shapes, -self.offset);
        self.shapes = shapes;
        Ok(())
    }

    fn uid_map(&self, renames: &HashMap<String, String>) -> HashMap<(String, Part), usize> {
        self.shapes
            .iter()
            .map(|s| {
                (
                    (
                        renames.get(&s.id).cloned().unwrap_or_else(|| s.id.clone()),
                        s.part,
                    ),
                    s.uid,
                )
            })
            .collect()
    }

    /// Read the SVG again, keeping every object's uid: after fonts were
    /// added, so lettering set in a font that has only now arrived is
    /// drawn in it rather than in the stand-in it was read with. (A new
    /// revision, so it's planned again.)
    pub fn reload_fonts(&mut self) -> Result<()> {
        // (Settings changed since it was last written, a stitch type say,
        // are written into it first: what's read back keeps them.)
        self.sync()?;
        let uids = self.uid_map(&HashMap::new());
        self.import(&uids)
    }

    /// The fonts this document's text names (the first of each list, not
    /// `serif` and the like), each once, as named.
    pub fn lettering_fonts(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for (name, _) in self.lettering_texts() {
            if !out.iter().any(|f| f.eq_ignore_ascii_case(&name)) {
                out.push(name);
            }
        }
        out
    }

    /// Each font the document's text names (as [`Self::lettering_fonts`]
    /// has them) with the text it's named on: all that's inside the `text`,
    /// `tspan` or `textPath` naming it. One read of the SVG for them all.
    pub fn lettering_texts(&self) -> Vec<(String, String)> {
        match crate::svg::parse_xml(&self.xml) {
            Ok(doc) => crate::svg::named_fonts(&doc),
            Err(_) => Vec::new(),
        }
    }

    /// Write current settings into the XML and re-import from it.
    pub fn sync(&mut self) -> Result<()> {
        // (Guides left by a change of stitch type, whoever made it.)
        for s in &mut self.shapes {
            if s.satin_guides.is_some() && !s.keeps_satin_guides() {
                s.satin_guides = None;
            }
        }
        let (xml, renames) = self.render_xml()?;
        // Nothing to write (the settings are in the SVG already): no need to
        // read it all back in.
        if xml == self.xml && renames.is_empty() {
            return Ok(());
        }
        let uids = self.uid_map(&renames);
        // A canvas that changed size (it follows the hoop) moves the px
        // origin, which is where shapes are measured from: move the offset
        // with it, so nothing moves on the hoop.
        let before = self.root_transform()?;
        self.xml = xml;
        let after = self.root_transform()?;
        self.offset = self.offset
            + P::new(
                ((after[4] - before[4]) * PX_TO_UNITS).round(),
                ((after[5] - before[5]) * PX_TO_UNITS).round(),
            );
        self.removed_parts = self
            .removed_parts
            .iter()
            .map(|(id, p)| (renames.get(id).cloned().unwrap_or(id.clone()), *p))
            .collect();
        // Serialization reproduces the current geometry. Settings are tracked
        // separately; writing their tokens must not turn an image edit into a replan.
        let plan_rev = self.plan_rev;
        let result = self.import(&uids);
        self.plan_rev = plan_rev;
        result
    }

    /// The words of a name someone typed for an object, as they go into
    /// its id: letters, digits and the like, with the characters ids keep
    /// for other things (`_ , ;` between words, `=` in a setting, `#`
    /// before a number) read as spaces. An error if nothing's left, or if
    /// a word is a stitch setting (`satin`, `trim`, `a=45`): in an id that
    /// would change how the object sews, not what it's called.
    pub fn name_words_typed(name: &str) -> Result<Vec<String>> {
        let words: Vec<String> = name
            .split(|c: char| c.is_whitespace() || matches!(c, '_' | ',' | ';' | '=' | '#' | '"'))
            .filter(|w| !w.is_empty())
            .map(str::to_string)
            .collect();
        if words.is_empty() {
            bail!("a name needs at least one letter or number");
        }
        if let Some(w) = words.iter().find(|w| {
            crate::params::is_param_token(w)
                || Params::parse(w) != Params::default()
                || w.to_ascii_lowercase().starts_with("tl-")
        }) {
            bail!("\"{w}\" is a stitch setting, so it can't be part of a name");
        }
        Ok(words)
    }

    /// Give the object at `index` a name (see [`Document::name_words_typed`]
    /// for what a name can be). The name is the element's: a fill and its
    /// outline share it, and its settings stay as they are.
    pub fn rename(&mut self, index: usize, name: &str) -> Result<()> {
        let words = Self::name_words_typed(name)?;
        let Some(shape) = self.shapes.get(index) else {
            bail!("no such object");
        };
        if shape.id.is_empty() {
            bail!("this object can't be named");
        }
        if svg::name_words(&shape.id) == words {
            return Ok(());
        }
        self.renaming = Some((shape.id.clone(), words));
        let done = self.sync();
        self.renaming = None;
        done
    }

    /// The SVG with every object's settings written into its id.
    pub fn to_svg(&self) -> Result<String> {
        let xml = self.render_xml()?.0;
        if self.references.is_empty() {
            return Ok(xml);
        }
        references::restore(&xml, &self.references)
    }

    /// Opaque source of an ordinary SVG image by its stable element id.
    /// Geometry, transforms and presentation remain in `xml`; this never
    /// decodes or fetches the source.
    pub fn reference_source(&self, id: &str) -> Result<Option<&references::ReferenceSource>> {
        references::source_for_id(&self.xml, &self.references, id)
    }

    /// SVG for sharing and cloud: excludes all image elements.
    pub fn to_svg_without_references(&self) -> Result<String> {
        references::reference_free_svg(&self.render_xml()?.0)
    }

    pub fn save(&mut self, path: Option<&Path>) -> Result<PathBuf> {
        let path = match path.or(self.path.as_deref()) {
            Some(p) => p.to_path_buf(),
            None => bail!("no file name yet; use Save As"),
        };
        self.sync()?;
        let xml = if self.references.is_empty() {
            std::borrow::Cow::Borrowed(self.xml.as_str())
        } else {
            std::borrow::Cow::Owned(references::restore(&self.xml, &self.references)?)
        };
        crate::safe_write::write(&path, xml.as_bytes())
            .with_context(|| format!("writing {}", path.display()))?;
        self.file = Some(FileContents::of(xml.as_bytes()));
        if self.path.as_deref() != Some(path.as_path()) {
            self.name = path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            self.path = Some(path.clone());
        }
        Ok(path)
    }

    /// Remove a shape. The SVG element goes too once none of its parts remain.
    pub fn delete(&mut self, index: usize) -> Result<()> {
        self.delete_many(&[index])
    }

    /// Remove shapes (indices into `shapes` as they are now), reading the
    /// SVG once for all of them. Elements go once none of their parts remain.
    pub fn delete_many(&mut self, indices: &[usize]) -> Result<()> {
        let mut idx: Vec<usize> = indices.to_vec();
        self.expand_traces(&mut idx);
        let traces: HashSet<_> = idx.iter()
            .filter_map(|&i| self.trace_id(i).map(str::to_owned))
            .collect();
        idx.sort_unstable();
        idx.dedup();
        if let Some(&i) = idx.last()
            && i >= self.shapes.len()
        {
            bail!("no object {i}");
        }
        let doomed: HashSet<usize> = idx.iter().copied().collect();
        let mut gone = Vec::new();
        let mut kept = Vec::with_capacity(self.shapes.len() - doomed.len());
        for (i, s) in std::mem::take(&mut self.shapes).into_iter().enumerate() {
            if doomed.contains(&i) {
                gone.push(s);
            } else {
                kept.push(s);
            }
        }
        self.shapes = kept;
        let left: HashSet<&str> = self.shapes.iter().map(|s| s.id.as_str()).collect();
        for g in &traces {
            self.traces.remove(g);
        }
        let mut whole = traces;
        // An outline deleted from a shape that stays: the stroke comes off
        // the element (so it isn't there, switched off, the next time the
        // file is opened).
        let mut unstroke: Vec<String> = Vec::new();
        for s in gone {
            if left.contains(s.id.as_str()) {
                // The element's other part stays.
                if s.part == Part::Stroke {
                    unstroke.push(s.id.clone());
                }
                self.removed_parts.insert((s.id, s.part));
            } else {
                whole.insert(s.id);
            }
        }
        if !unstroke.is_empty() {
            let mut writes = Vec::new();
            {
                let doc = crate::svg::parse_xml(&self.xml).context("parsing document")?;
                let by_id = elements_by_id(&doc);
                for id in &unstroke {
                    if let Some(w) = by_id
                        .get(id.as_str())
                        .and_then(|n| stroke_style_write(*n, "stroke:none"))
                    {
                        writes.push((id.clone(), w));
                    }
                }
            }
            let mut edits = Vec::with_capacity(writes.len());
            for (id, w) in writes {
                edits.push(w);
                // (Nothing left to remember as removed.)
                self.removed_parts.remove(&(id, Part::Stroke));
            }
            self.xml = apply_edits(&self.xml, edits);
            self.rev = next_rev();
            self.plan_rev = self.rev;
        }
        if whole.is_empty() {
            return Ok(());
        }
        let doc = crate::svg::parse_xml(&self.xml).context("parsing document")?;
        let mut ranges = Vec::with_capacity(whole.len());
        let mut found: HashSet<&str> = HashSet::new();
        for n in doc.descendants().filter(|n| n.is_element()) {
            if let Some(id) = n.attribute("id")
                && whole.contains(id)
                && found.insert(id)
            {
                ranges.push(n.range());
            }
        }
        if let Some(id) = whole.iter().find(|id| !found.contains(id.as_str())) {
            bail!("element {id} not found");
        }
        drop(doc);
        // Outer non-overlapping ranges only; one inside another goes with it.
        ranges.sort_by_key(|r| (r.start, std::cmp::Reverse(r.end)));
        let mut outer: Vec<(std::ops::Range<usize>, String)> = Vec::new();
        for r in ranges {
            if outer.last().is_none_or(|(o, _)| r.start >= o.end) {
                outer.push((r, String::new()));
            }
        }
        self.xml = apply_edits(&self.xml, outer);
        for id in &whole {
            self.text_trees.remove(id);
        }
        self.rev = next_rev();
        self.plan_rev = self.rev;
        Ok(())
    }

    /// Add SVG artwork (a complete `<svg>` document) to the canvas. Returns
    /// the indices of the new shapes. Stitch settings in the artwork's ids apply.
    /// Place imports vector artwork; open the document to keep its references.
    pub fn add_svg(&mut self, fragment: &str, place: Placement) -> Result<Vec<usize>> {
        if root_tag(fragment)
            .is_some_and(|t| t.contains(SETTINGS_ATTR) || t.contains(OLD_SETTINGS_ATTR))
        {
            return self.place_design(fragment, place);
        }
        self.sync()?;
        let frag = svg::parse_tree(fragment.as_bytes()).context("parsing the added SVG")?;
        let Some(bbox) = frag
            .root()
            .abs_stroke_bounding_box()
            .filter(|b| b.width() > 0.0 || b.height() > 0.0)
        else {
            bail!("the added SVG has nothing visible in it");
        };
        let normalized = svg::normalized_for_placement(&frag)?;
        // usvg drops private attributes. Carry the original threads by
        // path id before prepare_ids disambiguates a second placement.
        use crate::formats::read::{THREAD_ATTR, THREAD_ATTRS};
        let normalized = if fragment.contains(THREAD_ATTR) {
            let source = svg::parse_xml(fragment)?;
            let threads: HashMap<_, _> = source.descendants()
                .filter(|n| n.has_attribute(THREAD_ATTR))
                .filter_map(|n| Some((n.attribute("id")?, THREAD_ATTRS.map(|a| (a, n.attribute(a))))))
                .collect();
            let doc = svg::parse_xml(&normalized)?;
            let edits = doc.descendants().filter_map(|n| {
                let id = n.attribute_node("id")?;
                let attrs: String = threads
                    .get(id.value())?
                    .iter()
                    .filter_map(|&(attr, value)| Some(format!(r#" {attr}="{}""#, xml_escape(value?))))
                    .collect();
                let at = id.range().end;
                Some((at..at, attrs))
            }).collect();
            apply_edits(&normalized, edits)
        } else {
            normalized
        };
        let ndoc = crate::svg::parse_xml(&normalized).context("normalizing the added SVG")?;
        let root = ndoc.root_element();
        let inner_start = root
            .first_child()
            .map(|c| c.range().start)
            .unwrap_or(root.range().end);
        let inner_end = root
            .last_child()
            .map(|c| c.range().end)
            .unwrap_or(inner_start);
        let inner = &normalized[inner_start..inner_end];
        // A drawing whose viewBox isn't its size comes out of usvg in one
        // group, there only to scale it: not a group anyone made, though it
        // would show as one (everything added, selected and listed as one
        // thing). What's in it comes in bare, and its scale goes on the
        // wrapper. (A group with an id, or with anything else to say, is
        // the drawing's own, and stays.)
        let kids: Vec<_> = root.children().filter(|c| c.is_element()).collect();
        let scaler = match kids.as_slice() {
            [g] | [_, g]
                if g.tag_name().name() == "g"
                    && g.attributes().all(|a| a.name() == "transform")
                    && g.children().any(|c| c.is_element())
                    && kids[..kids.len() - 1]
                        .iter()
                        .all(|d| d.tag_name().name() == "defs") =>
            {
                Some(*g)
            }
            _ => None,
        };
        let (inner, lead) = match scaler {
            Some(g) => {
                let defs = kids[..kids.len() - 1]
                    .iter()
                    .map(|d| &normalized[d.range()])
                    .collect::<String>();
                let (a, b) = (
                    g.first_child().map_or(g.range().end, |c| c.range().start),
                    g.last_child().map_or(g.range().end, |c| c.range().end),
                );
                (
                    format!("{defs}{}", &normalized[a..b]),
                    g.attribute("transform")
                        .map_or(crate::geom::IDENTITY, edit::parse_transform),
                )
            }
            None => (inner.to_string(), crate::geom::IDENTITY),
        };

        // Fragment px → main px.
        let (fw, fh) = (bbox.width() as f64, bbox.height() as f64);
        let fc = (bbox.x() as f64 + fw / 2.0, bbox.y() as f64 + fh / 2.0);
        let s = place.scale(fw, fh);
        let (cx, cy) = place.center_mm.unwrap_or((0.0, 0.0));
        let target = (
            (cx * 10.0 + self.offset.x) / PX_TO_UNITS,
            (cy * 10.0 + self.offset.y) / PX_TO_UNITS,
        );
        let m_px = [s, 0.0, 0.0, s, target.0 - s * fc.0, target.1 - s * fc.1];
        // Main px → main user units: invert the root transform.
        let root_ts = self.root_transform()?;
        let w = mat_mul(
            mat_inv(root_ts).ok_or_else(|| anyhow!("document root transform isn't invertible"))?,
            m_px,
        );
        // (With the scale of the group left out, if one was.)
        let w = mat_mul(w, lead);

        self.next_group += 1;
        let gid = format!("tl-added-{}", self.next_group);
        // (usvg writes a text's path as `xlink:href`, a prefix this file
        // may not have.)
        let names: Vec<_> = root
            .namespaces()
            .filter_map(|n| Some((n.name()?.to_string(), n.uri().to_string())))
            .filter(|(p, _)| p != "xml")
            .collect();
        let group = format!(
            "<g id=\"{gid}\" transform=\"matrix({} {} {} {} {} {})\"{}>{inner}</g>\n",
            w[0], w[1], w[2], w[3], w[4], w[5],
            edit::xmlns(&names),
        );
        insert_before_root_close(&mut self.xml, &group)?;
        let before: HashSet<(String, Part)> =
            self.shapes.iter().map(|s| (s.id.clone(), s.part)).collect();
        let (xml, _) = prepare_ids(&self.xml, &mut self.next_group)?;
        self.xml = xml;
        let uids = self.uid_map(&HashMap::new());
        self.import(&uids)?;
        Ok(self
            .shapes
            .iter()
            .enumerate()
            .filter(|(_, s)| !before.contains(&(s.id.clone(), s.part)))
            .map(|(i, _)| i)
            .collect())
    }

    /// Place a design ZigZag saved. Its objects are copied from it and
    /// pasted here, so they keep all that's theirs alone: stitches edited
    /// by hand, effects, live corners, satin guides, text on its arc, and
    /// their groups' names.
    fn place_design(&mut self, saved: &str, place: Placement) -> Result<Vec<usize>> {
        let mut from = Document::from_svg(saved, "", None).context("parsing the added SVG")?;
        // (With the width its lines are drawn at.)
        let mut b = crate::geom::Bounds::empty();
        for s in &from.shapes {
            let own = svg::shapes_bounds(std::slice::from_ref(s));
            let half = match &s.geometry {
                Geometry::Stroke { width, .. } => width / 2.0,
                Geometry::Fill { .. } => 0.0,
            };
            if !own.is_empty() {
                b.add(own.min - P::new(half, half));
                b.add(own.max + P::new(half, half));
            }
        }
        if b.is_empty() {
            bail!("the added SVG has nothing visible in it");
        }
        let s = place.scale(b.width() / PX_TO_UNITS, b.height() / PX_TO_UNITS);
        let (x, y) = place.center_mm.unwrap_or((0.0, 0.0));
        let mut to = P::new(x * 10.0, y * 10.0) - b.center() * s;
        if s == 1.0 {
            // (By whole 0.1 mm units: its stitches are on the machine's
            // grid, and stay the ones it was saved with.)
            to = P::new(to.x.round(), to.y.round());
        }
        let all: Vec<usize> = (0..from.shapes.len()).collect();
        from.transform(&all, [s, 0.0, 0.0, s, to.x, to.y])?;
        let all: Vec<usize> = (0..from.shapes.len()).collect();
        let copied = from.copy(&all)?;
        self.paste(&copied, P::default())
    }

    /// Place a file in this design (Illustrator's Place): SVG artwork as
    /// [`Document::add_svg`] adds it, a raster logo traced first, or a
    /// machine file as [`Document::place_stitch_file`] places it. Returns
    /// the indices of the new shapes.
    pub fn place_file(&mut self, path: &Path, place: Placement) -> Result<Vec<usize>> {
        self.incomplete = false;
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
        if crate::formats::READABLE_FORMATS.contains(&ext.as_str()) {
            let name = path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            let file = crate::formats::read::read_stitch_file_at(&bytes, path)?;
            return self.place_stitches(&file, &ext, &name, place);
        }
        let svg = if crate::trace::is_image(&ext) {
            crate::trace::trace_bytes(&bytes, &crate::trace::TraceOptions::default())
                .with_context(|| format!("tracing {}", path.display()))?
                .svg
        } else {
            String::from_utf8(bytes).map_err(|_| {
                anyhow!(
                    "{} isn't a file ZigZag can place: it places SVG, images to trace, and {} machine files",
                    path.display(),
                    crate::formats::READABLE_FORMATS.join("/").to_uppercase()
                )
            })?
        };
        self.add_svg(&svg, place)
    }

    /// Place a machine file's stitches (`ext` names its format): manual
    /// stitches at the size they were digitized (scaled, they'd be longer or
    /// shorter than they were made to be), in one group named `name` (the
    /// file's name), so the design comes in as one thing.
    pub fn place_stitch_file(
        &mut self,
        bytes: &[u8],
        ext: &str,
        name: &str,
        place: Placement,
    ) -> Result<Vec<usize>> {
        let file = crate::formats::read::read_stitch_file(bytes, ext)?;
        self.place_stitches(&file, ext, name, place)
    }

    fn place_stitches(
        &mut self,
        file: &crate::formats::read::StitchFile,
        ext: &str,
        name: &str,
        place: Placement,
    ) -> Result<Vec<usize>> {
        if file
            .blocks
            .iter()
            .all(|b| b.runs.iter().all(|r| r.is_empty()))
        {
            bail!(
                "the {} file has no stitches in it",
                ext.to_ascii_uppercase()
            );
        }
        file.check_vp3_import(ext)?;
        self.incomplete = file.incomplete;
        let svg = crate::formats::read::import_svg(file, ext, Some(&placed_group_id(name)));
        let added = self.add_svg(&svg, place)?;
        // The id keeps only words that aren't stitch settings: the group's
        // name is the file's, whole.
        let group = added
            .first()
            .and_then(|&i| self.shapes[i].groups.first().cloned());
        if let Some(g) = group
            && !name.trim().is_empty()
        {
            self.xml = with_group_name(&self.xml, &g, name.trim())?;
            self.read_again()?;
        }
        Ok(added)
    }

    /// The objects' names, as [`svg::display_names`] has them, except that
    /// an object with no name of its own, called what its group is, has
    /// the group's whole name (a placed file of one run: the file's).
    pub fn object_names(&self) -> Vec<String> {
        let mut names = svg::display_names(&self.shapes);
        for (n, s) in names.iter_mut().zip(&self.shapes) {
            if let Some(full) = self.group_names.get(&s.label) {
                let base = svg::name_words(&s.label).join(" ");
                if let Some(rest) = n.strip_prefix(base.as_str()) {
                    *n = format!("{full}{rest}");
                }
            }
        }
        names
    }

    /// The name a group was given (see `group_names`), if it has one beyond
    /// its id.
    pub fn group_name(&self, id: &str) -> Option<&str> {
        self.group_names.get(id).map(String::as_str)
    }

    /// The transform from root user units to px (viewBox scaling).
    fn root_transform(&self) -> Result<[f64; 6]> {
        // It depends only on the root element's attributes (viewBox, size):
        // edits inside the document leave it as it was.
        let key = match root_tag(&self.xml) {
            Some(tag) => {
                use std::hash::{Hash, Hasher};
                let mut h = std::collections::hash_map::DefaultHasher::new();
                tag.hash(&mut h);
                h.finish()
            }
            None => self.rev,
        };
        if let Ok(c) = self.root_ts.lock()
            && let Some((k, m)) = *c
            && k == key
        {
            return Ok(m);
        }
        let m = Self::measure_root_transform(&self.xml)?;
        if let Ok(mut c) = self.root_ts.lock() {
            *c = Some((key, m));
        }
        Ok(m)
    }

    /// What [`HOOP_ORIGIN`] says. (From the drawing's origin, the center of
    /// ZigZag's own canvas, so a change of hoop doesn't change it.)
    fn hoop_origin(&self) -> Result<String> {
        let ts = self.root_transform()?;
        let d = self.offset - P::new((ts[4] * PX_TO_UNITS).round(), (ts[5] * PX_TO_UNITS).round());
        Ok(format!("{} {}", d.x, d.y))
    }

    fn measure_root_transform(xml: &str) -> Result<[f64; 6]> {
        let path = transform_probe("tl-probe");
        let extract = |tree: &usvg::Tree| -> Option<[f64; 6]> {
            let t = tree.node_by_id("tl-probe")?.abs_transform();
            Some([
                t.sx as f64,
                t.ky as f64,
                t.kx as f64,
                t.sy as f64,
                t.tx as f64,
                t.ty as f64,
            ])
        };
        // Fast path: probe only the root `<svg ...>` start tag + probe path +
        // closing tag instead of cloning and parsing the entire SVG.
        if !xml.contains("<style")
            && let Some(tag) = root_tag(xml)
            && !tag.ends_with("/>")
        {
            let name_end = tag[1..]
                .find(|c: char| c.is_whitespace() || c == '>' || c == '/')
                .unwrap_or(0);
            let name = &tag[1..1 + name_end];
            if !name.is_empty() {
                let mut probe = String::with_capacity(tag.len() + path.len() + name.len() + 3);
                probe.push_str(tag);
                probe.push_str(&path);
                probe.push_str("</");
                probe.push_str(name);
                probe.push('>');
                if let Ok(tree) = svg::parse_tree(probe.as_bytes())
                    && let Some(m) = extract(&tree)
                {
                    return Ok(m);
                }
            }
        }
        let mut probe = xml.to_owned();
        insert_before_root_close(&mut probe, &path)?;
        let tree = svg::parse_tree(probe.as_bytes())?;
        extract(&tree).ok_or_else(|| anyhow!("probe vanished"))
    }

    /// Serialize: ids rewritten from current settings. Returns old id → new id.
    fn render_xml(&self) -> Result<(String, HashMap<String, String>)> {
        let doc = crate::svg::parse_xml(&self.xml).context("parsing document")?;
        // Sewing order is only written when it differs from document order.
        let doc_order: Vec<(String, Part)> = {
            let pos: HashMap<&str, usize> = doc
                .descendants()
                .filter(|n| n.is_element())
                .filter_map(|n| n.attribute("id"))
                .enumerate()
                .map(|(i, id)| (id, i))
                .collect();
            let mut v: Vec<(String, Part)> =
                self.shapes.iter().map(|s| (s.id.clone(), s.part)).collect();
            v.sort_by_key(|(id, part)| {
                (
                    pos.get(id.as_str()).copied().unwrap_or(usize::MAX),
                    *part as u8,
                )
            });
            v
        };
        let current: Vec<(String, Part)> =
            self.shapes.iter().map(|s| (s.id.clone(), s.part)).collect();
        // What each object's groups give it.
        let mut given: HashMap<&[String], Option<svg::Given>> = HashMap::new();
        for s in &self.shapes {
            given.entry(s.given_by()).or_insert_with_key(|groups| svg::Given::by(groups));
        }
        // (Nor from the order they're read in: a group can say when what's
        // in it is sewn.)
        let write_order = doc_order != current
            || !self.shapes.is_sorted_by_key(|s| {
                given[s.given_by()].as_ref().and_then(|g| g.order(s.part)).unwrap_or(u32::MAX)
            });

        let mut ids = CopyIds::default();
        ids.used.extend(
            doc.descendants()
                .filter(|n| n.is_element() && !DRAWABLE.contains(&n.tag_name().name()))
                .filter_map(|n| n.attribute("id").map(str::to_string)),
        );
        let mut edits: Vec<(std::ops::Range<usize>, String)> = Vec::new();
        let mut renames = HashMap::new();
        // Each element's shapes, looked up rather than searched for (a
        // stitch file opened as SVG has thousands).
        let mut index: HashMap<(&str, Part), usize> = HashMap::with_capacity(self.shapes.len());
        for (i, s) in self.shapes.iter().enumerate() {
            index.entry((s.id.as_str(), s.part)).or_insert(i);
        }
        let removed: HashSet<(&str, Part)> = self
            .removed_parts
            .iter()
            .map(|(id, p)| (id.as_str(), *p))
            .collect();
        for n in doc
            .descendants()
            .filter(|n| n.is_element() && DRAWABLE.contains(&n.tag_name().name()))
        {
            let Some(id_attr) = n.attribute_node("id") else {
                continue;
            };
            let id = id_attr.value();
            let fill = index.get(&(id, Part::Fill)).copied();
            let stroke = index.get(&(id, Part::Stroke)).copied();
            let fill_removed = removed.contains(&(id, Part::Fill));
            let stroke_removed = removed.contains(&(id, Part::Stroke));
            if fill.is_none() && stroke.is_none() && !fill_removed && !stroke_removed {
                ids.used.insert(id.to_string());
                continue;
            }
            if let Some(i) = fill {
                let attr = crate::stitch::satin_guides::ATTR;
                let text = self.shapes[i].guides().map(|g| g.text());
                match (n.attributes().find(|a| a.name() == attr), text) {
                    (Some(a), Some(text)) => edits.push((a.range_value(), xml_escape(&text))),
                    (Some(a), None) => edits.push((a.range(), String::new())),
                    (None, Some(text)) => {
                        let at = n.range().start
                            + 1
                            + n.tag_name().name().len()
                            + root_prefix_len(&self.xml, n.range().start);
                        edits.push((at..at, format!(" {attr}=\"{}\"", xml_escape(&text))));
                    }
                    _ => {}
                }
            }
            let own = |i: usize| -> Params {
                let s = &self.shapes[i];
                Params {
                    thread: (s.color != s.paint).then_some(s.color),
                    order: write_order.then_some(i as u32),
                    trim_before: s
                        .params
                        .trim_before
                        .and_then(|on| s.trim_before_setting(on)),
                    ..s.params.clone()
                }
            };
            let skip = Params {
                kind: Some(Kind::Skip),
                ..Params::default()
            };
            // Stitches edited by hand, in an attribute of their own (far
            // too many for an id): written where they've changed, taken
            // out where the object has none any more.
            for (attr, part) in [
                (crate::edited::ATTR, fill),
                (crate::edited::STROKE_ATTR, stroke),
            ] {
                let want = part.and_then(|i| self.shapes[i].stitches.as_deref());
                match (n.attributes().find(|a| a.name() == attr), want) {
                    (Some(a), Some(s)) if a.value() != s.text() => {
                        edits.push((a.range_value(), s.text().to_string()));
                    }
                    (Some(a), None) => {
                        // (With the space before it.)
                        let r = a.range();
                        let from = if self.xml.as_bytes().get(r.start.wrapping_sub(1))
                            .is_some_and(u8::is_ascii_whitespace)
                        {
                            r.start - 1
                        } else {
                            r.start
                        };
                        edits.push((from..r.end, String::new()));
                    }
                    (None, Some(s)) => {
                        let at = n.range().start
                            + 1
                            + n.tag_name().name().len()
                            + root_prefix_len(&self.xml, n.range().start);
                        edits.push((at..at, format!(" {attr}=\"{}\"", s.text())));
                    }
                    _ => {}
                }
            }
            let has_fill = fill.is_some() || fill_removed;
            let mut tokens = Vec::new();
            if let Some(i) = fill {
                tokens.extend(own(i).tokens());
            } else if fill_removed {
                tokens.extend(skip.tokens());
            }
            let stroke_params = stroke.map(own).or(stroke_removed.then(|| skip.clone()));
            if let Some(p) = stroke_params {
                if stroke.is_some() && svg::inkstitch::needs_run_defaults(n, &p) {
                    // Preserve Ink/Stitch's attributes for other editors, even on Reset.
                    let at = id_attr.range().end;
                    edits.push((at..at, format!(r#" {}="1""#, svg::inkstitch::RUN_DEFAULTS)));
                }
                let toks = p.tokens();
                if has_fill {
                    tokens.extend(toks.into_iter().map(|t| format!("stroke.{t}")));
                } else {
                    // Even a stroke-only element needs a stroke-specific
                    // override if a group supplies one.
                    let stroke_trim = stroke
                        .is_some_and(|i| self.shapes[i].inherited_stroke_trim_before().is_some());
                    tokens.extend(toks.into_iter().map(|t| {
                        if stroke_trim && t.starts_with("trimbefore=") {
                            format!("stroke.{t}")
                        } else {
                            t
                        }
                    }));
                }
            }
            // (What a group in the file gives, turned off on this one.)
            if let Some(i) = fill.or(stroke)
                && let Some(from) = &given[self.shapes[i].given_by()]
            {
                let words = tokens.join(" ");
                if fill.is_some() && from.add_to(&words, Part::Fill, true) {
                    tokens.push(svg::OWN_ONLY.into());
                }
                if stroke.is_some() && from.add_to(&words, Part::Stroke, has_fill) {
                    let of = if has_fill { "stroke." } else { "" };
                    tokens.push(format!("{of}{}", svg::OWN_ONLY));
                }
            }
            let words = match &self.renaming {
                Some((of, words)) if of == id => words.clone(),
                _ => svg::name_words(id),
            };
            let mut parts: Vec<String> = words;
            parts.extend(tokens);
            // Text records itself in its id too (it outlives Illustrator
            // there); outlines made from text keep the record, so they can
            // be turned back into text.
            match fill.or(stroke) {
                Some(i) if self.lettering_ids.contains(id) => {
                    if let Some(spec) = self.lettering_at(i, Some(n)) {
                        parts.extend(spec.id_tokens());
                    }
                }
                _ => parts.extend(lettering::type_tokens(id)),
            }
            let base = if parts.is_empty() {
                id.to_string()
            } else {
                parts.join("_")
            };
            let new_id = if ids.used.insert(base.clone()) {
                base
            } else {
                ids.fresh(&base)
            };
            if new_id != id {
                edits.push((id_attr.range_value(), xml_escape(&new_id)));
                renames.insert(id.to_string(), new_id);
            }
        }
        // Whatever points at a renamed id by name follows it: `<use>`
        // copies and `<textPath>` (usvg drops one whose target is gone).
        if !renames.is_empty() {
            // A rule such as #leaf { fill: red } stops matching as soon
            // as stitch settings are written into the id, before Copy
            // gets to read the object's style.
            let css = carry::css_of(&doc);
            let source = (!css.is_empty()).then(|| carry::Source::new(&self.xml, &doc, &css));
            for n in doc.descendants().filter(|n| n.is_element()) {
                if let Some(source) = &source
                    && n.attribute("id").is_some_and(|id| renames.contains_key(id))
                {
                    source.keep_id_style(n, &mut edits);
                }
                for a in n.attributes().filter(|a| a.name() == "href") {
                    if let Some(new_id) = a.value().strip_prefix('#').and_then(|o| renames.get(o)) {
                        edits.push((a.range_value(), format!("#{}", xml_escape(new_id))));
                    }
                }
            }
        }
        // Document settings on the root element.
        let root = doc.root_element();
        // Where the design is on the hoop, if it isn't where it would be put
        // when it's opened: in the middle.
        let b = svg::shapes_bounds(&self.shapes);
        let c = b.center();
        let centered = if b.is_empty() {
            self.references.is_empty()
        } else {
            c.x.abs().max(c.y.abs()) < 0.499
        };
        let said = root.attributes().find(|a| a.name() == HOOP_ORIGIN);
        if said.is_some() || !centered || !self.traces.is_empty() {
            let value = self.hoop_origin()?;
            match said {
                Some(a) => edits.push((a.range_value(), value)),
                None => {
                    let at = root.range().start
                        + 1
                        + root.tag_name().name().len()
                        + root_prefix_len(&self.xml, root.range().start);
                    edits.push((at..at, format!(" {HOOP_ORIGIN}=\"{value}\"")));
                }
            }
        }
        let settings = self.settings.format();
        match root.attributes().find(|a| a.name() == SETTINGS_ATTR) {
            Some(a) => edits.push((a.range_value(), settings)),
            None => match root.attributes().find(|a| a.name() == OLD_SETTINGS_ATTR) {
                // A file from when the app was called Threadline: rename the attribute.
                Some(a) => {
                    edits.push((a.range_qname(), SETTINGS_ATTR.into()));
                    edits.push((a.range_value(), settings));
                }
                None => {
                    let at = root.range().start
                        + 1
                        + root.tag_name().name().len()
                        + root_prefix_len(&self.xml, root.range().start);
                    edits.push((at..at, format!(" {SETTINGS_ATTR}=\"{settings}\"")));
                }
            },
        }
        // ZigZag's own canvas is the hoop: it follows the hoop's size. (A
        // drawing's own canvas, Illustrator's or Inkscape's, stays as it is.)
        let (hw, hh) = self.settings.hoop;
        if let Some((w, h)) = hoop_canvas(root)
            && ((w - hw).abs() > 1e-6 || (h - hh).abs() > 1e-6)
        {
            for (name, value) in [
                ("width", format!("{}mm", mm_text(hw))),
                ("height", format!("{}mm", mm_text(hh))),
                (
                    "viewBox",
                    format!(
                        "{} {} {} {}",
                        mm_text(-hw / 2.0),
                        mm_text(-hh / 2.0),
                        mm_text(hw),
                        mm_text(hh)
                    ),
                ),
            ] {
                if let Some(a) = root.attributes().find(|a| a.name() == name) {
                    edits.push((a.range_value(), value));
                }
            }
        }
        let xml = apply_edits(&self.xml, edits);
        Ok((xml, renames))
    }

    /// Plan options for this document's settings.
    pub fn plan_options(&self) -> crate::design::PlanOptions {
        let (vp3_threads, vp3_by_color) = self.vp3_threads();
        crate::design::PlanOptions {
            fabric: self.settings.fabric(),
            remove_overlaps: self.settings.remove_overlaps,
            hat_order: self.settings.hat_order,
            group_colors: self.settings.group_colors,
            connect: self.settings.connect_mm * 10.0,
            blend: self.settings.blend_mm * 10.0,
            // (Only where it's asked about: the plan needn't be made
            // again for a new cloth color otherwise. A way drawn by
            // hand through two points or more is joined where it shows
            // least, which is judged against the cloth too.)
            cloth: if self.settings.blend_mm > 0.0
                || self.shapes.iter().any(|s| s.params.via.as_ref().is_some_and(|v| v.len() >= 2))
            {
                self.settings.cloth
            } else {
                crate::design::PlanOptions::default().cloth
            },
            over_sewn: self.settings.over_sewn,
            // (A hair under, so a stitch that's exactly the shortest
            // allowed isn't dropped for a rounding error in its length.)
            min_stitch: self.settings.min_stitch_mm * 10.0 - 1e-6,
            letters: self.letter_marks(),
            vp3_threads,
            vp3_by_color,
            applique_marks: self.applique_marks(),
            ..Default::default()
        }
    }

    /// The appliqué steps a PES said its objects are, by element id: of
    /// those still in the thread it gave them.
    fn applique_marks(&self) -> HashMap<String, crate::params::AppliqueStep> {
        if self.originals.values().all(|o| o.step.is_none()) {
            return HashMap::new();
        }
        self.shapes
            .iter()
            .filter_map(|s| {
                let o = self.originals.get(&s.id)?;
                Some((s.id.clone(), o.step.filter(|_| o.color == Some(s.color))?))
            })
            .collect()
    }

    /// The VP3 threads of the objects there are: each object's own, by
    /// element id, and each color's (see
    /// [`crate::design::PlanOptions::vp3_by_color`]).
    fn vp3_threads(&self) -> (HashMap<String, crate::formats::read::Vp3Thread>, HashMap<[u8; 3], crate::formats::read::Vp3Thread>) {
        let mut own = HashMap::new();
        let mut by_color = HashMap::new();
        if self.originals.is_empty() {
            return (own, by_color);
        }
        for s in &self.shapes {
            let Some(t) = self.originals.get(&s.id).and_then(|t| t.vp3.as_ref()) else {
                continue;
            };
            let sewn = !s.params.hidden() && s.params.kind != Some(Kind::Skip);
            if sewn && t.color() == s.color {
                by_color.entry(s.color).or_insert_with(|| t.clone());
            }
            own.entry(s.id.clone()).or_insert_with(|| t.clone());
        }
        (own, by_color)
    }

    /// Multiline texts and texts with explicit letter links, with
    /// where each glyph is: for the planner (see
    /// [`crate::design::PlanOptions::letters`]). Laid out only for those
    /// texts: most documents have none.
    pub fn letter_marks(&self) -> Vec<(usize, Vec<crate::design::LetterMark>)> {
        self.shapes
            .iter()
            .enumerate()
            .filter_map(|(i, s)| {
                let said = s.params.letters.as_deref().unwrap_or(&[]);
                // (Its Link Letters: only a text has one, and anything
                // else is told apart at once, a text's settings kept.)
                let text = self.lettering(i);
                let multiline = text.as_ref().is_some_and(|t| t.text.contains('\n'))
                    && matches!(s.params.kind, Some(crate::params::Kind::Satin | crate::params::Kind::Fill | crate::params::Kind::Run))
                    && s.stitches.is_none();
                let link = text.as_ref()
                    .and_then(|t| t.link)
                    .map(|(how, mm)| (how, mm * 10.0));
                if !multiline && said.is_empty() && link.is_none() {
                    return None;
                }
                let breaks: Vec<_> = text.as_ref().filter(|_| multiline).into_iter()
                    .flat_map(|t| t.text.chars().enumerate())
                    .filter_map(|(k,c)| (c == '\n').then_some(k)).collect();
                let mut marks = self.letter_places_by_line(i, said, &breaks);
                for m in &mut marks {
                    m.link = link;
                }
                (!marks.is_empty()).then_some((i, marks))
            })
            .collect()
    }

    /// Where each glyph of text `i` is, in text order, with what `said`
    /// has it say of the thread after it. Empty if it isn't a text.
    pub fn letter_places(
        &self,
        i: usize,
        said: &[(usize, crate::params::Link)],
    ) -> Vec<crate::design::LetterMark> {
        self.letter_places_by_line(i, said, &[])
    }

    fn letter_places_by_line(
        &self, i: usize, said: &[(usize, crate::params::Link)], breaks: &[usize],
    ) -> Vec<crate::design::LetterMark> {
        self.glyph_boxes(i)
            .iter()
            .enumerate()
            .map(|(k, g)| crate::design::LetterMark {
                line: breaks.partition_point(|&at| at < g.chars.start),
                corners: [g.left.0, g.right.0, g.right.1, g.left.1],
                after: said.iter().find(|l| l.0 == k).map(|l| l.1),
                link: None,
            })
            .collect()
    }

    /// A map from the commands of the machine file `file` (written from
    /// `d`, this document's plan, in format `ext`) to the objects they're
    /// for, so a checker can name the shape behind a stitch: the objects,
    /// and the runs of commands for each. `None` for a format that has no
    /// such map (the Skitch's PEN).
    pub fn object_map(
        &self,
        d: &crate::design::Design,
        ext: &str,
        file: &str,
    ) -> Option<serde_json::Value> {
        use serde_json::json;
        let ranges = crate::formats::object_ranges(d, ext, &self.settings.export_options())?;
        let names = svg::display_names(&self.shapes);
        let mut commands = vec![0usize; self.shapes.len()];
        let mut stitches = vec![0usize; self.shapes.len()];
        for r in &ranges {
            if let Some(i) = r.shape.filter(|&i| i < self.shapes.len()) {
                commands[i] += r.last - r.first + 1;
                stitches[i] += r.stitches.map_or(0, |(a, b)| b - a + 1);
            }
        }
        let mm = |v: f64| (v * 10.0).round() / 100.0;
        Some(json!({
            "file": file,
            "format": ext.to_ascii_lowercase(),
            "numbering": "Commands are numbered from 0 in the order the file has them: every stitch, jump, trim, change of thread and the end. first_stitch and last_stitch number the stitches (needle points) alone. The locks and the jump that begin an object's stitches, and the lock and trim that end them, count as that object's; travel to an object counts as its.",
            "coordinates": "at_mm is where a range begins: millimetres, +x right, +y down, as the design is planned",
            "objects": self.shapes.iter().enumerate().filter(|(i, _)| commands[*i] > 0).map(|(i, s)| json!({
                "index": i,
                "name": names.get(i),
                "id": s.id,
                "kind": s.params.kind.unwrap_or(Kind::Fill).name(),
                "commands": commands[i],
                "stitches": stitches[i],
            })).collect::<Vec<_>>(),
            "ranges": ranges.iter().map(|r| json!({
                "first": r.first,
                "last": r.last,
                "first_stitch": r.stitches.map(|s| s.0),
                "last_stitch": r.stitches.map(|s| s.1),
                "object": r.shape,
                "at_mm": [mm(r.at.x), mm(r.at.y)],
            })).collect::<Vec<_>>(),
        }))
    }

    /// Where the object map for a machine file goes: beside it, as
    /// `<file>.objects.json`.
    pub fn object_map_path(file: &Path) -> PathBuf {
        let mut name = file.file_name().unwrap_or_default().to_os_string();
        name.push(".objects.json");
        file.with_file_name(name)
    }

    pub fn plan(&self) -> crate::design::Design {
        crate::design::plan(&self.name, &self.shapes, &self.plan_options())
    }

    /// [`Document::plan`], re-planning only what changed since `cache` was filled.
    pub fn plan_cached(&self, cache: &mut crate::design::PlanCache) -> crate::design::Design {
        crate::design::plan_cached(&self.name, &self.shapes, &self.plan_options(), cache)
    }
}

/// Elements by id (the first with each), to look up rather than search for.
/// The elements whose own stroke can be set: plain shapes (not text, and
/// not a `<use>`, whose look is its original's).
const STROKED: [&str; 6] = ["path", "rect", "circle", "ellipse", "polygon", "polyline"];

/// The edit that gives element `n` the stroke `decl` says (`stroke:…`
/// declarations, `;` between them), in place of any it has: where in the
/// SVG to write, and what. In `style`, which wins over a stylesheet's rule
/// and over stroke attributes on the element. None for an element whose
/// stroke isn't its own to set.
pub(super) fn stroke_style_write(
    n: roxmltree::Node,
    decl: &str,
) -> Option<(std::ops::Range<usize>, String)> {
    own_style_write(n, "stroke", decl)
}

/// The same for whichever properties begin with `prefix`: `decl` in place of
/// any element `n` has.
pub(super) fn own_style_write(
    n: roxmltree::Node,
    prefix: &str,
    decl: &str,
) -> Option<(std::ops::Range<usize>, String)> {
    if !STROKED.contains(&n.tag_name().name()) {
        return None;
    }
    match n
        .attributes()
        .find(|a| a.namespace().is_none() && a.name() == "style")
    {
        Some(a) => {
            let mut decls: Vec<&str> = a
                .value()
                .split(';')
                .map(str::trim)
                .filter(|d| {
                    let name = d.split(':').next().unwrap_or("").trim();
                    !d.is_empty() && !name.to_ascii_lowercase().starts_with(prefix)
                })
                .collect();
            decls.push(decl);
            Some((a.range_value(), xml_escape(&decls.join(";"))))
        }
        None => {
            let at = n.attributes().find(|a| a.name() == "id")?.range().start;
            Some((at..at, format!("style=\"{}\" ", xml_escape(decl))))
        }
    }
}

pub(super) fn elements_by_id<'a, 'input>(
    doc: &'a roxmltree::Document<'input>,
) -> HashMap<&'a str, roxmltree::Node<'a, 'input>> {
    let mut out = HashMap::new();
    for n in doc.descendants().filter(|n| n.is_element()) {
        if let Some(id) = n.attribute("id") {
            out.entry(id).or_insert(n);
        }
    }
    out
}

/// A stylesheet can hide ordinary paths or leave them unpainted.
pub(super) fn transform_probe(id: &str) -> String {
    format!(
        r#"<path xmlns="http://www.w3.org/2000/svg" id="{id}" d="M0 0 L1 0 L0 1 Z" style="display:inline;visibility:visible;fill:black;stroke:none"/>"#
    )
}

/// The root element's start tag (`<svg ...>`), past any XML declaration,
/// comments and doctype; none if it can't be found that simply.
fn root_tag(xml: &str) -> Option<&str> {
    let mut at = 0;
    loop {
        let start = at + xml[at..].find('<')?;
        let rest = &xml[start..];
        if rest.starts_with("<!--") {
            at = start + rest.find("-->")? + 3;
        } else if rest.starts_with("<?") {
            at = start + rest.find("?>")? + 2;
        } else if rest.starts_with("<!") {
            // A doctype; with an internal subset, it ends at `]>`.
            let end = match (rest.find('['), rest.find('>')) {
                (Some(b), Some(g)) if b < g => rest.find("]>")? + 2,
                (_, Some(g)) => g + 1,
                _ => return None,
            };
            at = start + end;
        } else {
            let mut quote = None;
            for (i, c) in rest.char_indices() {
                match (quote, c) {
                    (None, '"' | '\'') => quote = Some(c),
                    (Some(q), c) if c == q => quote = None,
                    (None, '>') => return Some(&rest[..=i]),
                    _ => {}
                }
            }
            return None;
        }
    }
}

/// Apply non-overlapping byte-range edits to `src` in a single linear pass.
///
/// Edits are sorted stably by `(range.start, range.end)`, so multiple
/// insertions at the same offset keep their input order, and an insertion at
/// `p..p` precedes a replacement `p..q`.
pub(crate) fn apply_edits(
    src: &str,
    mut edits: Vec<(std::ops::Range<usize>, String)>,
) -> String {
    if edits.is_empty() {
        return src.to_string();
    }
    edits.sort_by_key(|(r, _)| (r.start, r.end));
    let delta: isize = edits
        .iter()
        .map(|(r, s)| s.len() as isize - (r.end - r.start) as isize)
        .sum();
    let cap = (src.len() as isize + delta).max(0) as usize;
    let mut out = String::with_capacity(cap);
    let mut pos = 0;
    for (r, text) in edits {
        debug_assert!(r.start >= pos, "overlapping edits: {pos} > {}", r.start);
        if r.start > pos {
            out.push_str(&src[pos..r.start]);
        }
        out.push_str(&text);
        pos = pos.max(r.end);
    }
    out.push_str(&src[pos..]);
    out
}

/// The size (mm) of ZigZag's own canvas: a root `width`/`height` in mm
/// whose `viewBox` is the same size, centered on (0, 0), as a new document
/// has. None for any other canvas (a drawing's own).
pub(super) fn hoop_canvas(root: roxmltree::Node) -> Option<(f64, f64)> {
    let mm = |name: &str| -> Option<f64> {
        root.attribute(name)?
            .trim()
            .strip_suffix("mm")?
            .parse()
            .ok()
    };
    let (w, h) = (mm("width")?, mm("height")?);
    let vb: Vec<f64> = root
        .attribute("viewBox")?
        .split([' ', ','])
        .filter(|t| !t.is_empty())
        .map(|t| t.parse().ok())
        .collect::<Option<_>>()?;
    let close = |a: f64, b: f64| (a - b).abs() < 1e-6;
    (vb.len() == 4
        && close(vb[2], w)
        && close(vb[3], h)
        && close(vb[0], -w / 2.0)
        && close(vb[1], -h / 2.0))
    .then_some((w, h))
}

/// A length in mm as the canvas writes it: no more decimals than it needs.
fn mm_text(v: f64) -> String {
    let s = format!("{:.3}", v);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.into() }
}

/// Length of a namespace prefix on the root tag (`<svg:svg` → 4).
fn root_prefix_len(xml: &str, start: usize) -> usize {
    let tag = &xml[start + 1..];
    let end = tag
        .find(|c: char| c.is_whitespace() || c == '>' || c == '/')
        .unwrap_or(0);
    tag[..end].find(':').map(|i| i + 1).unwrap_or(0)
}

/// `snippet` as it goes among `root`'s children: where the file writes SVG
/// with a prefix (`<svg:svg>`), its plain names have to be said to be SVG.
pub(super) fn among_children<'a>(root: roxmltree::Node, snippet: &'a str) -> std::borrow::Cow<'a, str> {
    match root.tag_name().namespace() {
        Some(svg) if root.default_namespace() != Some(svg) => {
            format!("<g xmlns=\"{svg}\">{snippet}</g>").into()
        }
        _ => snippet.into(),
    }
}

/// Insert `snippet` just before the root `<svg>` closing tag, however it's
/// written: `</svg >`, `</svg:svg>`, a self-closing `<svg .../>`, or one
/// with comments after it.
pub(super) fn insert_before_root_close(xml: &mut String, snippet: &str) -> Result<()> {
    // As nearly every file ends, so it needn't be read to find it.
    let end = xml.trim_end().len();
    if xml[..end].ends_with("</svg>") {
        xml.insert_str(end - "</svg>".len(), snippet);
        return Ok(());
    }
    let doc = crate::svg::parse_xml(xml)?;
    let root = doc.root_element();
    let range = root.range();
    let snippet = &*among_children(root, snippet);
    if xml[range.clone()].ends_with("/>") {
        let start = range.start + 1;
        let len = root.tag_name().name().len() + root_prefix_len(xml, range.start);
        let closing = format!(">{snippet}</{}>", &xml[start..start + len]);
        xml.replace_range(range.end - 2..range.end, &closing);
    } else {
        let close = xml[..range.end]
            .rfind("</")
            .ok_or_else(|| anyhow!("document has no closing </svg>"))?;
        xml.insert_str(close, snippet);
    }
    Ok(())
}

pub(super) fn translate(shapes: &mut [Shape], d: P) {
    for s in shapes {
        s.origin = s.origin + d;
        if let Some(g) = &mut s.satin_guides {
            g.transform(crate::geom::translation(d));
        }
        match &mut s.geometry {
            Geometry::Fill { rings, .. } => rings.iter_mut().flatten().for_each(|p| *p = *p + d),
            Geometry::Stroke { lines, .. } => lines
                .iter_mut()
                .flat_map(|(l, _)| l)
                .for_each(|p| *p = *p + d),
        }
    }
}

fn root_settings(xml: &str) -> Settings {
    crate::svg::parse_xml(xml)
        .ok()
        .and_then(|d| {
            let root = d.root_element();
            root.attribute(SETTINGS_ATTR)
                .or_else(|| root.attribute(OLD_SETTINGS_ATTR))
                .map(Settings::parse)
        })
        .unwrap_or_default()
}

/// `s` as it's written in an attribute, whichever quotes that's in (a file
/// from elsewhere may use single ones), or as text.
pub(crate) fn xml_escape(s: &str) -> String {
    // (Once through, and not at all for most: an embedded picture is tens
    // of megabytes with nothing in it to escape.)
    let Some(first) = s.find(['&', '"', '\'', '<', '>']) else {
        return s.to_owned();
    };
    let mut out = String::with_capacity(s.len() + 16);
    out.push_str(&s[..first]);
    for c in s[first..].chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            c => out.push(c),
        }
    }
    out
}

impl Document {
    /// The prompt an agent made object `i` for, if it was kept.
    /// The thread the machine file object `i` was opened from gave it, if
    /// it came from one.
    pub fn original_thread(&self, i: usize) -> Option<&crate::formats::read::OriginalThread> {
        self.originals.get(&self.shapes.get(i)?.id)
    }

    /// Whether objects are in other colors than the machine file they came
    /// from gave them (so [`Document::restore_original_colors`] would do
    /// something).
    pub fn recolored_from_file(&self) -> bool {
        self.shapes.iter().any(|s| {
            self.originals
                .get(&s.id)
                .and_then(|o| o.color)
                .is_some_and(|c| c != s.color)
        })
    }

    /// Every object opened from a machine file back in the color the file
    /// gave it. How many changed.
    pub fn restore_original_colors(&mut self) -> usize {
        let mut n = 0;
        for s in &mut self.shapes {
            if let Some(c) = self.originals.get(&s.id).and_then(|o| o.color)
                && s.color != c
            {
                s.color = c;
                n += 1;
            }
        }
        n
    }

    /// Whether objects came from a machine file that gave no colors (DST,
    /// EXP): theirs were made up.
    pub fn colors_missing_from_file(&self) -> bool {
        self.shapes
            .iter()
            .any(|s| self.originals.get(&s.id).is_some_and(|o| o.color.is_none()))
    }

    /// The thread a machine file named for color `c`, where objects still
    /// in that color are the file's own in it.
    pub fn file_thread(&self, c: [u8; 3]) -> Option<&crate::formats::read::FileThread> {
        self.shapes.iter().find_map(|s| {
            let o = self.originals.get(&s.id)?;
            (s.color == c && o.color == Some(c)).then_some(o.thread.as_ref()?)
        })
    }

    /// Each color a machine file named a thread for, with that thread
    /// (see [`Document::file_thread`]).
    pub fn file_threads(&self) -> Vec<([u8; 3], crate::formats::read::FileThread)> {
        let mut out: Vec<([u8; 3], crate::formats::read::FileThread)> = Vec::new();
        for s in &self.shapes {
            if out.iter().any(|(c, _)| *c == s.color) {
                continue;
            }
            if let Some(t) = self.file_thread(s.color) {
                out.push((s.color, t.clone()));
            }
        }
        out
    }

    pub fn prompt(&self, i: usize) -> Option<&str> {
        self.prompts
            .get(&self.shapes.get(i)?.id)
            .map(String::as_str)
    }

    /// Keep `prompt` with objects `indices` (on their elements, so it's
    /// saved, copied and moved with them); replaces any kept before.
    pub fn set_prompt(&mut self, indices: &[usize], prompt: &str) -> Result<()> {
        let uids: HashSet<usize> = indices
            .iter()
            .filter_map(|&i| self.shapes.get(i))
            .map(|s| s.uid)
            .collect();
        if uids.is_empty() {
            return Ok(());
        }
        self.sync()?;
        let ids: HashSet<String> = self
            .shapes
            .iter()
            .filter(|s| uids.contains(&s.uid))
            .map(|s| s.id.clone())
            .collect();
        // (A line break kept as one: a bare one in an attribute reads back
        // as a space.)
        let value = xml_escape(prompt).replace('\n', "&#10;");
        let doc = crate::svg::parse_xml(&self.xml).context("parsing document")?;
        let by_id = elements_by_id(&doc);
        let mut edits: Vec<(std::ops::Range<usize>, String)> = Vec::new();
        for id in &ids {
            let Some(n) = by_id.get(id.as_str()) else {
                continue;
            };
            match n.attributes().find(|a| a.name() == PROMPT_ATTR) {
                Some(a) => edits.push((a.range_value(), value.clone())),
                None => {
                    let at = n.range().start
                        + 1
                        + n.tag_name().name().len()
                        + root_prefix_len(&self.xml, n.range().start);
                    edits.push((at..at, format!(" {PROMPT_ATTR}=\"{value}\"")));
                }
            }
        }
        drop(by_id);
        drop(doc);
        self.xml = apply_edits(&self.xml, edits);
        let map = self.uid_map(&HashMap::new());
        self.import(&map)
    }
}

/// The highest number among the ids ZigZag numbers (`tl-drawing-7`, `tl-7`,
/// `drawing_7_fill`…) in a document. The ones it makes from here on come
/// after it, so none is the id of something an earlier session left in
/// the file: two things with one id are told apart by neither.
fn highest_numbered_id(xml: &str) -> usize {
    let Ok(doc) = crate::svg::parse_xml(xml) else {
        return 0;
    };
    doc.descendants()
        .filter_map(|n| n.attribute("id"))
        .filter_map(|id| {
            let digits = match id.strip_prefix("tl-") {
                Some(rest) => rest.rsplit('-').next()?,
                None => id.strip_prefix("drawing_")?.split('_').next()?,
            };
            digits.parse::<usize>().ok()
        })
        // (A number someone made up, too big to count on from, isn't one
        // of these.)
        .filter(|&n| n < 1_000_000_000)
        .max()
        .unwrap_or(0)
}

/// The attribute a group's name is kept in when its id can't hold all of
/// it. ZigZag's own: Illustrator writes `data-name`, with names that are
/// the id's settings spelled out (`Face fill angle=45`), and those are left
/// to the id.
pub const GROUP_NAME_ATTR: &str = "data-zigzag-name";

/// The id of a placed machine file's group: the file's name, in words that
/// aren't stitch settings (a file called `rose satin.pes` mustn't turn its
/// stitches into a satin). Its whole name goes in [`GROUP_NAME_ATTR`].
fn placed_group_id(name: &str) -> String {
    let words: Vec<&str> = name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty() && !crate::params::is_param_token(w))
        .collect();
    if words.is_empty() || words[0].starts_with(|c: char| c.is_ascii_digit()) {
        let mut id = String::from("placed");
        for w in words {
            id.push('_');
            id.push_str(w);
        }
        id
    } else {
        words.join("_")
    }
}

/// `xml` with the group `id` named `name` (its [`GROUP_NAME_ATTR`] set,
/// or replaced).
fn with_group_name(xml: &str, id: &str, name: &str) -> Result<String> {
    let doc = crate::svg::parse_xml(xml).context("parsing document")?;
    let g = doc
        .descendants()
        .find(|n| n.is_element() && n.tag_name().name() == "g" && n.attribute("id") == Some(id))
        .ok_or_else(|| anyhow!("there's no group {id}"))?;
    let value = xml_escape(name);
    let mut out = xml.to_string();
    if let Some(a) = g.attributes().find(|a| a.name() == GROUP_NAME_ATTR) {
        out.replace_range(a.range_value(), &value);
    } else {
        let at = g
            .attributes()
            .find(|a| a.name() == "id")
            .map(|a| a.range().end)
            .ok_or_else(|| anyhow!("group {id} has no id attribute"))?;
        out.insert_str(at, &format!(" {GROUP_NAME_ATTR}=\"{value}\""));
    }
    Ok(out)
}

/// Give every drawable element a unique id: `tl-N` for a missing one, a
/// `_#N` suffix on a repeat.
fn prepare_ids(xml: &str, counter: &mut usize) -> Result<(String, usize)> {
    let doc = crate::svg::parse_xml(xml).context("parsing SVG")?;
    let mut seen: HashSet<String> = HashSet::new();
    let all_ids: HashSet<&str> = doc
        .descendants()
        .filter_map(|n| n.attribute("id"))
        .collect();
    let mut edits: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    let mut fresh = |seen: &HashSet<String>| loop {
        *counter += 1;
        let id = format!("tl-{}", *counter);
        if !all_ids.contains(id.as_str()) && !seen.contains(&id) {
            return id;
        }
    };
    // A repeated id: keep the name and settings, add a `_#N` suffix.
    let repeat = |value: &str, seen: &mut HashSet<String>| {
        let base = value.rsplit_once("_#").map_or(value, |(b, _)| b);
        let mut k = 2;
        let mut id = format!("{base}_#{k}");
        while all_ids.contains(id.as_str()) || seen.contains(&id) {
            k += 1;
            id = format!("{base}_#{k}");
        }
        seen.insert(id.clone());
        id
    };
    // Groups need a unique id so they can be told apart (and selected as a
    // group): the same artwork placed twice makes two groups, not one.
    for n in doc
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "g")
    {
        if n.ancestors()
            .any(|a| a.is_element() && NON_RENDERED.contains(&a.tag_name().name()))
        {
            continue;
        }
        if let Some(a) = n.attributes().find(|a| a.name() == "id") {
            if seen.insert(a.value().to_string()) {
                continue;
            }
            let id = repeat(a.value(), &mut seen);
            edits.push((a.range_value(), xml_escape(&id)));
            continue;
        }
        let id = fresh(&seen);
        seen.insert(id.clone());
        let at =
            n.range().start + 1 + n.tag_name().name().len() + root_prefix_len(xml, n.range().start);
        edits.push((at..at, format!(" id=\"{id}\"")));
    }
    for n in doc.descendants().filter(|n| {
        n.is_element()
            && (DRAWABLE.contains(&n.tag_name().name()) || n.tag_name().name() == "image")
    }) {
        if n.ancestors()
            .any(|a| a.is_element() && NON_RENDERED.contains(&a.tag_name().name()))
        {
            continue;
        }
        // Text content elements (tspan) are part of their <text>.
        match n.attributes().find(|a| a.name() == "id") {
            Some(a) if !seen.contains(a.value()) => {
                seen.insert(a.value().to_string());
            }
            Some(a) => {
                // The same artwork added twice: the copy keeps its name and
                // stitch settings (they're in the id).
                let id = repeat(a.value(), &mut seen);
                edits.push((a.range_value(), xml_escape(&id)));
            }
            None => {
                let id = fresh(&seen);
                seen.insert(id.clone());
                let at = n.range().start
                    + 1
                    + n.tag_name().name().len()
                    + root_prefix_len(xml, n.range().start);
                edits.push((at..at, format!(" id=\"{id}\"")));
            }
        }
    }
    let n = edits.len();
    let out = apply_edits(xml, edits);
    Ok((out, n))
}

use crate::geom::{affine_inv as mat_inv, affine_mul as mat_mul};

#[cfg(test)]
mod tests {
    #[test]
    fn group_threads_off_is_saved_and_sews_as_listed() {
        // Red, blue, red apart: grouped, two blocks; as listed, three.
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="20mm" viewBox="0 0 60 20">
            <rect id="a" x="1" y="1" width="10" height="10" fill="#c00000"/>
            <rect id="b" x="21" y="1" width="10" height="10" fill="#0000c0"/>
            <rect id="c" x="41" y="1" width="10" height="10" fill="#c00000"/>
        </svg>"##;
        let mut d = Document::from_svg(svg, "t", None).unwrap();
        assert!(d.settings.group_colors);
        assert_eq!(d.plan().blocks.len(), 2);
        d.settings.group_colors = false;
        assert_eq!(d.plan().blocks.len(), 3);
        let saved = d.to_svg().unwrap();
        assert!(saved.contains("group=0"), "{saved}");
        let back = Document::from_svg(&saved, "t", None).unwrap();
        assert!(!back.settings.group_colors);
        // On again: nothing said, as before there was a setting.
        let mut back = back;
        back.settings.group_colors = true;
        assert!(!back.to_svg().unwrap().contains("group="));
    }

    /// A start or end point at the far end of an open line stays there when
    /// objects are moved, and when the design is saved and opened again
    /// (issue 178: it went to the line's beginning, and the run was sewn
    /// back to it).
    #[test]
    fn a_point_at_the_far_end_of_a_line_stays_there() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
            <path id="a_run" d="M10 80 L10 20 L25 50" fill="none" stroke="#000" stroke-width="0.3"/>
            <path id="b_run" d="M50 80 L50 20 L65 50" fill="none" stroke="#000" stroke-width="0.3"/>
        </svg>"##;
        for far_is_start in [true, false] {
            let mut d = Document::from_svg(svg, "t", None).unwrap();
            for s in &mut d.shapes {
                // (As clicked on the canvas: the line's own last point.)
                let Geometry::Stroke { lines, .. } = &s.geometry else { panic!("not a line") };
                let (first, last) = (lines[0].0[0], *lines[0].0.last().unwrap());
                let at = |p| crate::design::outline_param(&s.geometry, p);
                let (near, far) = (at(first), at(last));
                (s.params.start, s.params.end) = if far_is_start { (far, near) } else { (near, far) };
            }
            let stitches = d.plan().stitch_count();
            let check = |d: &Document, when: &str| {
                for s in &d.shapes {
                    let Geometry::Stroke { lines, .. } = &s.geometry else { panic!("not a line") };
                    let far = if far_is_start { s.params.start } else { s.params.end };
                    let at = crate::design::outline_at(&s.geometry, far.unwrap()).unwrap();
                    let last = *lines[0].0.last().unwrap();
                    assert!(at.dist(last) < 1.0, "{when}, {}: {at:?}, not {last:?}", s.id);
                }
            };
            check(&d, "set");
            // Twice: what's written the first time is read, and written again.
            for when in ["moved", "moved again"] {
                d.transform(&[0, 1], [1.0, 0.0, 0.0, 1.0, 50.0, 0.0]).unwrap();
                check(&d, when);
                assert_eq!(d.plan().stitch_count(), stitches, "{when}");
            }
            let back = Document::from_svg(&d.to_svg().unwrap(), "t", None).unwrap();
            check(&back, "opened again");
            assert_eq!(back.plan().stitch_count(), stitches, "opened again");
        }
    }

    /// What Blend comes to on the designs in `ZIGZAG_DESIGNS`: the cuts
    /// with it off, and at 6 and 12 mm (with the gaps it sews across).
    #[test]
    #[ignore]
    fn blend_on_designs_of_your_own() {
        let Some(dir) = std::env::var_os("ZIGZAG_DESIGNS") else {
            return;
        };
        let mut files: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|e| e == "svg"))
            .collect();
        files.sort();
        for f in files {
            let Ok(mut d) = super::Document::open(&f) else {
                continue;
            };
            let mut row = format!("{:<18}", f.file_name().unwrap().to_string_lossy());
            for b in [0.0, 6.0, 12.0] {
                d.settings.blend_mm = b;
                let t = std::time::Instant::now();
                let p = d.plan();
                let ms = t.elapsed().as_millis();
                let bent = p.blends.iter().filter(|w| w.len() > 2).count();
                row.push_str(&format!(" [{ms} ms, {bent} bent]"));
                let shows: f64 = crate::checks::exposed_travel(&p).iter().map(|e| e.mm).sum();
                row.push_str(&format!(
                    "  blend {b:>2}: {:>3} cuts, {:>3} blended, {:>5.1} mm showing",
                    p.trim_count(),
                    p.blends.len(),
                    shows
                ));
            }
            eprintln!("{row}");
        }
    }

    use super::*;

    const ILLUSTRATOR: &str = r##"<?xml version="1.0" encoding="UTF-8"?>
<!-- Generator: Adobe Illustrator 28.0 -->
<svg version="1.1" id="Layer_1" xmlns="http://www.w3.org/2000/svg" width="50.8mm" height="50.8mm" viewBox="0 0 144 144">
  <style type="text/css">.st0{fill:#E8A33C;} .st1{fill:none;stroke:#2F4858;stroke-width:4;}</style>
  <g id="fill_a_x3D_45">
    <rect x="8" y="8" width="128" height="128" fill="#2F4858"/>
  </g>
  <circle id="sun" class="st0" cx="94" cy="52" r="16"/>
  <path class="st1" d="M20,110 L124,110"/>
  <circle cx="40" cy="40" r="10" fill="#C9452E" stroke="#000" stroke-width="1"/>
</svg>"##;

    fn by_name<'a>(d: &'a Document, words: &str) -> &'a Shape {
        d.shapes
            .iter()
            .find(|s| svg::name_words(&s.id).join(" ") == words)
            .unwrap()
    }

    #[test]
    fn a_file_with_a_doctype_opens_and_is_edited() {
        // As Illustrator's "Save As SVG" writes it, entities and all.
        let svg = r##"<?xml version="1.0" encoding="utf-8"?>
<!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN" "http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd" [
  <!ENTITY ns_extend "http://ns.adobe.com/Extensibility/1.0/">
]>
<svg version="1.1" xmlns:x="&ns_extend;" xmlns="http://www.w3.org/2000/svg" width="40mm" height="40mm" viewBox="0 0 40 40">
  <rect id="a" x="5" y="5" width="10" height="10" fill="#c00"/>
  <rect id="b" x="20" y="20" width="10" height="10" fill="#00c"/>
</svg>"##;
        let mut d = Document::from_svg(svg, "t", None).unwrap();
        assert_eq!(d.shapes.len(), 2);
        // Each edit parses the document again, the line still in it.
        d.transform(&[0], [1.0, 0.0, 0.0, 1.0, 1.0, 0.0]).unwrap();
        d.delete_many(&[1]).unwrap();
        let saved = d.to_svg().unwrap();
        assert!(saved.contains("<!DOCTYPE"));
        assert_eq!(Document::from_svg(&saved, "t", None).unwrap().shapes.len(), 1);
    }

    #[test]
    fn numbering_starts_after_the_numbers_in_the_file() {
        let svg = |ids: &[&str]| {
            let inner: String = ids.iter().map(|id| format!(r#"<g id="{id}"/>"#)).collect();
            format!(r#"<svg xmlns="http://www.w3.org/2000/svg">{inner}</svg>"#)
        };
        assert_eq!(highest_numbered_id(&svg(&["wave", "fill_a=45"])), 0);
        assert_eq!(
            highest_numbered_id(&svg(&[
                "tl-arc-4",
                "tl-9",
                "drawing_12_fill",
                "tl-lettering-3",
                "tl-drawing-7",
                "wave_#40",
                // (Not a number to count on from.)
                "tl-drawing-99999999999999999999999",
            ])),
            12
        );
    }

    #[test]
    fn groups_are_tracked_even_without_ids() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">
          <g id="Layer_1">
            <g><rect x="0" y="0" width="10" height="10" fill="#f00"/><rect x="20" y="0" width="10" height="10" fill="#0f0"/></g>
            <g id="leaf fill a=30"><circle cx="50" cy="50" r="10" fill="#00f"/><circle cx="80" cy="50" r="5" fill="#00f"/></g>
            <rect x="0" y="80" width="10" height="10" fill="#000"/>
          </g>
        </svg>"##;
        let d = Document::from_svg(svg, "t", None).unwrap();
        assert_eq!(d.shapes.len(), 5);
        let g0 = &d.shapes[0].groups;
        assert_eq!(
            g0.len(),
            1,
            "the unnamed group (Layer_1 is a layer): {g0:?}"
        );
        assert!(g0[0].starts_with("tl-"));
        assert_eq!(d.shapes[1].groups, *g0, "same unnamed group");
        assert_eq!(d.shapes[2].groups[0], "leaf fill a=30");
        assert_eq!(
            d.shapes[2].params.angle,
            Some(30.0),
            "group settings still apply"
        );
        assert!(d.shapes[4].groups.is_empty(), "loose in the layer");
        // The assigned group id survives saving.
        let again = Document::from_svg(&d.to_svg().unwrap(), "t", None).unwrap();
        assert_eq!(again.shapes[0].groups, *g0);
    }

    #[test]
    fn layers_are_not_groups_but_a_group_of_everything_is() {
        // Illustrator with one layer: the layer is the <svg>, and artwork
        // grouped in it is a real group even though it holds everything.
        let one = r##"<svg id="Layer_1" xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">
          <g><rect width="10" height="10"/><rect x="20" width="10" height="10"/></g>
        </svg>"##;
        let d = Document::from_svg(one, "t", None).unwrap();
        assert!(d.shapes.iter().all(|s| s.groups.len() == 1), "a group");

        // Inkscape layers and Figma's clipped frame are layers.
        let ink = r##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:inkscape="http://www.inkscape.org/namespaces/inkscape" viewBox="0 0 100 100">
          <g id="layer1" inkscape:groupmode="layer"><rect width="10" height="10"/><g id="pair"><rect x="20" width="10" height="10"/><rect x="40" width="10" height="10"/></g></g>
        </svg>"##;
        let d = Document::from_svg(ink, "t", None).unwrap();
        assert!(d.shapes[0].groups.is_empty());
        assert_eq!(d.shapes[1].groups, vec!["pair".to_string()]);
        let figma = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">
          <g clip-path="url(#c)"><rect width="10" height="10"/><rect x="20" width="10" height="10"/></g>
          <defs><clipPath id="c"><rect width="100" height="100"/></clipPath></defs>
        </svg>"##;
        let d = Document::from_svg(figma, "t", None).unwrap();
        assert!(d.shapes.iter().all(|s| s.groups.is_empty()));
    }

    /// Settings are written into ids, so whatever points at an id by name
    /// (a `<use>` copy) has to follow the rename.
    #[test]
    fn renaming_an_object_keeps_the_copies_that_point_at_it() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" viewBox="0 0 100 100">
          <path id="leaf" d="M0 0h20v20h-20z" fill="#0a0"/>
          <use xlink:href="#leaf" x="40"/>
          <use href="#leaf" y="40"/>
        </svg>"##;
        let mut d = Document::from_svg(svg, "t", None).unwrap();
        assert_eq!(d.shapes.len(), 3);
        d.sync().unwrap();
        assert_eq!(d.shapes.len(), 3, "after a sync");
        let saved = d.to_svg().unwrap();
        let again = Document::from_svg(&saved, "t", None).unwrap();
        assert_eq!(again.shapes.len(), 3, "after a save: {saved}");
    }

    #[test]
    fn an_object_can_be_renamed_and_keeps_everything_else() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">
          <path id="leaf_satin_w_x3D_2" d="M0 0h20v20h-20z" fill="#0a0" stroke="#050" stroke-width="2"/>
          <use href="#leaf_satin_w_x3D_2" x="40"/>
          <rect x="60" y="60" width="20" height="20" fill="#00a"/>
        </svg>"##;
        let mut d = Document::from_svg(svg, "t", None).unwrap();
        let names = |d: &Document| svg::display_names(&d.shapes);
        let before = d.shapes.len();
        let leaf = d
            .shapes
            .iter()
            .position(|s| s.label.contains("leaf"))
            .unwrap();
        let (kind, width, uid) = (
            d.shapes[leaf].params.kind,
            d.shapes[leaf].params.width,
            d.shapes[leaf].uid,
        );
        d.rename(leaf, "Oak Leaf").unwrap();
        // The name changed (for the fill and its outline alike); the
        // settings and its place didn't, nor did the copy of it, which is
        // an object of its own.
        assert_eq!(d.shapes.len(), before);
        assert_eq!(d.shapes[leaf].uid, uid);
        assert!(names(&d)[leaf].starts_with("Oak Leaf"), "{:?}", names(&d));
        assert_eq!(
            (d.shapes[leaf].params.kind, d.shapes[leaf].params.width),
            (kind, width)
        );
        let called = |what: &str| names(&d).iter().filter(|n| n.contains(what)).count();
        assert_eq!((called("Oak Leaf"), called("leaf")), (2, 2), "{:?}", names(&d));
        // It's in the file, and reads back.
        let out = d.to_svg().unwrap();
        assert!(out.contains("id=\"Oak_Leaf_"), "{out}");
        let again = Document::from_svg(&out, "t", None).unwrap();
        assert_eq!(again.shapes.len(), before);
        assert!(svg::display_names(&again.shapes)[leaf].starts_with("Oak Leaf"));
        // An object with no name of its own gets one. (By its uid: with
        // copies about, a sync can move objects in the list.)
        let rect_uid = d
            .shapes
            .iter()
            .find(|s| s.color == [0, 0, 0xaa])
            .unwrap()
            .uid;
        let at = |d: &Document| d.shapes.iter().position(|s| s.uid == rect_uid).unwrap();
        let rect = at(&d);
        d.rename(rect, "  back, panel ").unwrap();
        assert_eq!(names(&d)[at(&d)], "back panel");
        // The same name again changes nothing.
        let xml = d.xml.clone();
        let rect = at(&d);
        d.rename(rect, "back panel").unwrap();
        assert_eq!(d.xml, xml);
        // A name can't be nothing, or a stitch setting (which in an id
        // would change how the object sews).
        for bad in ["", "   ", "_;,", "satin", "Front Fill", "trim"] {
            let rect = at(&d);
            assert!(d.rename(rect, bad).is_err(), "{bad:?}");
        }
        assert_eq!(names(&d)[at(&d)], "back panel");
        // (An `=` can't make a setting of it: it's read as a space.)
        assert_eq!(Document::name_words_typed("a=45").unwrap(), ["a", "45"]);
        // Two objects can have the same name: the ids are told apart.
        let rect = at(&d);
        d.rename(rect, "Oak Leaf").unwrap();
        assert_eq!(d.shapes.len(), before);
        assert_eq!(
            names(&d)
                .iter()
                .filter(|n| n.starts_with("Oak Leaf"))
                .count(),
            3
        );
        let again = Document::from_svg(&d.to_svg().unwrap(), "t", None).unwrap();
        assert_eq!(again.shapes.len(), before);
    }

    #[test]
    fn placing_artwork_keeps_black_strokes_that_match_the_text_hairline() {
        // At this scale 0.0123 user units is a 1.23 mm stroke.
        let check = |letters: &str, objects: usize, strokes: usize| {
            let art = format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="40mm" viewBox="0 0 .6 .4">
                    <path id="edge_run" d="M.1 .26H.5" fill="none" stroke="#000000" stroke-width="0.0123"/>
                    {letters}
                </svg>"##
            );
            let mut d = Document::empty();
            let added = d.add_svg(&art, Placement::default()).unwrap();
            assert_eq!(added.len(), objects);
            let saved = d.to_svg().unwrap();
            assert_eq!(saved.matches(r#"stroke-width="0.0123""#).count(), strokes, "{saved}");
            assert!(!saved.contains("stroke-opacity"), "{saved}");
            let reopened = Document::from_svg(&saved, "placed", None).unwrap();
            assert_eq!(reopened.shapes.len(), objects);
            assert!(reopened.plan().bounds().width() >= 399.0);
        };
        check("", 1, 1);
        if std::env::var_os("ZIGZAG_FONT_DIR").is_none() {
            // One letter needs the temporary stroke. The other has its own.
            check(
                r##"<text id="letter" x=".08" y=".2" font-family="Hershey Sans" font-size=".1">I</text>
                    <text id="other" x=".3" y=".2" font-family="Hershey Sans" font-size=".1"
                          stroke="#000000" stroke-width="0.0123">I</text>"##,
                3,
                2,
            );
        }
    }

    #[test]
    fn placing_artwork_twice_makes_two_groups() {
        let art = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 20">
          <g id="pair"><rect width="10" height="10"/><rect x="20" width="10" height="10"/></g>
        </svg>"##;
        let mut d = Document::from_svg(art, "t", None).unwrap();
        d.add_svg(art, Placement::default()).unwrap();
        assert_eq!(d.shapes.len(), 4);
        let first = &d.shapes[0].groups;
        let second = &d.shapes[3].groups;
        assert_eq!(first, &vec!["pair".to_string()]);
        assert_eq!(second.len(), 1);
        assert_ne!(first, second, "each copy is its own group: {second:?}");
        assert_eq!(svg::name_words(&second[0]), vec!["pair"]);
    }

    #[test]
    fn adding_the_same_artwork_twice_keeps_each_objects_name_and_settings() {
        let star = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10">
            <polygon id="star satin" points="5,0 6,4 10,4 7,6 8,10 5,7 2,10 3,6 0,4 4,4" fill="#ff0"/></svg>"##;
        let mut d = Document::from_svg(ILLUSTRATOR, "t", None).unwrap();
        d.add_svg(star, Placement::default()).unwrap();
        let new = d.add_svg(star, Placement::default()).unwrap();
        assert_eq!(new.len(), 1);
        let s = &d.shapes[new[0]];
        assert_eq!(svg::name_words(&s.id), vec!["star"], "{}", s.id);
        assert_eq!(s.params.kind, Some(Kind::Satin));
    }

    #[test]
    fn duplicating_a_group_keeps_it_a_group() {
        let art = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 60 20">
          <g id="pair"><rect width="10" height="10"/><rect x="20" width="10" height="10"/></g>
          <rect x="45" width="10" height="10"/>
        </svg>"##;
        let mut d = Document::from_svg(art, "t", None).unwrap();
        // The group plus the loose rect: the group is rebuilt, the rect stays loose.
        let new = d.duplicate(&[0, 1, 2], P::new(30.0, 30.0)).unwrap();
        assert_eq!(new.len(), 3);
        let gs: Vec<&Vec<String>> = new.iter().map(|&i| &d.shapes[i].groups).collect();
        assert_eq!(gs[0].len(), 1);
        assert_eq!(gs[0], gs[1], "the copies share a new group");
        assert_ne!(gs[0][0], "pair");
        assert!(gs[2].is_empty());
        // Copying one piece of a group doesn't make a new group.
        let one = d.duplicate(&[0], P::new(30.0, 30.0)).unwrap();
        assert!(d.shapes[one[0]].groups.is_empty());
    }

    #[test]
    fn assigns_ids_and_centers() {
        let d = Document::from_svg(ILLUSTRATOR, "t", None).unwrap();
        assert_eq!(
            d.shapes.len(),
            5,
            "rect, sun, line, circle fill + circle stroke"
        );
        assert!(d.shapes.iter().all(|s| !s.id.is_empty()));
        let b = svg::shapes_bounds(&d.shapes);
        assert!(
            b.center().len() < 1.0,
            "centered on the hoop: {:?}",
            b.center()
        );
        assert_eq!(d.shapes[0].params.angle, Some(45.0), "group settings apply");
    }

    #[test]
    fn routes_stay_with_their_own_svg_part_after_saving() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="50mm" viewBox="0 0 100 50">
            <g id="group_via=direct">
                <path id="plain" d="M0 0 L10 0" stroke="#aa0000" fill="none"/>
                <path id="line_via=direct" d="M20 0 L30 0" stroke="#aa0000" fill="none"/>
                <rect id="both_via=10:20_stroke.via=30:40" x="40" y="5" width="10" height="10" fill="#aa0000" stroke="#aa0000"/>
            </g>
        </svg>"##;
        let doc = Document::from_svg(svg, "routes", None).unwrap();
        let reopened = Document::from_svg(&doc.to_svg().unwrap(), "routes", None).unwrap();
        for d in [&doc, &reopened] {
            assert_eq!(d.shapes.len(), 4);
            assert_eq!(d.shapes[0].params.via, None);
            assert_eq!(d.shapes[1].params.via, Some(Vec::new()));
            assert_eq!(d.shapes[2].params.via, Some(vec![crate::params::LinePoint::corner(10.0, 20.0)]));
            assert_eq!(d.shapes[3].params.via, Some(vec![crate::params::LinePoint::corner(30.0, 40.0)]));
        }
    }

    #[test]
    fn a_thread_route_moves_with_the_whole_design_only() {
        use crate::params::LinePoint;
        // Two rectangles; the second gets the thread by a way drawn by hand.
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="50mm" viewBox="0 0 100 50">
            <rect id="a" x="0" y="0" width="10" height="10" fill="#aa0000"/>
            <rect id="b_via=10:0+20:5" x="40" y="0" width="10" height="10" fill="#aa0000"/>
        </svg>"##;
        let mut d = Document::from_svg(svg, "routes", None).unwrap();
        let route = |d: &Document| d.shapes.iter().find_map(|s| s.params.via.clone());
        let b = d.shapes.iter().position(|s| s.params.via.is_some()).unwrap();
        // 5 mm to the right (50 drawing units): the second alone keeps its route.
        let right = crate::geom::translation(P::new(50.0, 0.0));
        d.transform(&[b], right).unwrap();
        assert_eq!(route(&d), Some(vec![LinePoint::corner(10.0, 0.0), LinePoint::corner(20.0, 5.0)]));
        // Both: the route goes with them, and is saved so.
        d.transform(&[0, 1], right).unwrap();
        let moved = Some(vec![LinePoint::corner(15.0, 0.0), LinePoint::corner(25.0, 5.0)]);
        assert_eq!(route(&d), moved);
        assert_eq!(route(&Document::from_svg(&d.to_svg().unwrap(), "routes", None).unwrap()), moved);
    }

    #[test]
    fn a_thread_route_turns_with_its_object() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="50mm" viewBox="0 0 100 50">
            <rect id="b_via=10:0+20:5:-2:0:2:0" x="40" y="0" width="10" height="10" fill="#aa0000"/>
        </svg>"##;
        let mut d = Document::from_svg(svg, "routes", None).unwrap();
        // 90 degrees about (5 mm, 0): (x, y) goes to (5 - y, x - 5), exact on
        // the 0.1 mm grid a route is kept to; a handle (a reach from its
        // point) only turns: (x, y) to (-y, x).
        d.transform(&[0], crate::geom::rotate_about(P::new(50.0, 0.0), 90.0)).unwrap();
        let curved = crate::params::LinePoint { x: 0.0, y: 15.0, h_in: (0.0, -2.0), h_out: (0.0, 2.0) };
        assert_eq!(d.shapes[0].params.via, Some(vec![crate::params::LinePoint::corner(5.0, 5.0), curved]));
    }

    #[test]
    fn the_routes_of_both_parts_of_an_element_move_with_it() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="50mm" viewBox="0 0 100 50">
            <rect id="both_via=10:20_stroke.via=30:40" x="40" y="5" width="10" height="10" fill="#aa0000" stroke="#aa0000"/>
        </svg>"##;
        let mut d = Document::from_svg(svg, "routes", None).unwrap();
        assert_eq!(d.shapes.len(), 2);
        // Only the fill part asked for: the element, and so the outline's route, moves.
        let fill = d.shapes.iter().position(|s| s.part == Part::Fill).unwrap();
        d.transform(&[fill], crate::geom::translation(P::new(50.0, 0.0))).unwrap();
        let routes: Vec<_> = d.shapes.iter().map(|s| s.params.via.clone()).collect();
        assert!(routes.contains(&Some(vec![crate::params::LinePoint::corner(15.0, 20.0)])), "{routes:?}");
        assert!(routes.contains(&Some(vec![crate::params::LinePoint::corner(35.0, 40.0)])), "{routes:?}");
    }

    #[test]
    fn settings_round_trip_through_ids() {
        let mut d = Document::from_svg(ILLUSTRATOR, "t", None).unwrap();
        let sun = d.shapes.iter().position(|s| s.id == "sun").unwrap();
        d.shapes[sun].params.kind = Some(Kind::Satin);
        d.shapes[sun].params.spacing = Some(0.35);
        d.shapes[sun].color = [10, 20, 30];
        let circle_stroke = d
            .shapes
            .iter()
            .position(|s| {
                s.part == Part::Stroke
                    && s.id.starts_with("tl-")
                    && matches!(s.geometry, Geometry::Stroke { width, .. } if width < 5.0)
            })
            .unwrap();
        d.shapes[circle_stroke].params.kind = Some(Kind::Skip);
        d.settings.fabric = "thin-cap".into();
        d.settings.hat_order = true;
        // Sew the sun first.
        let s = d.shapes.remove(sun);
        d.shapes.insert(0, s);

        let saved = d.to_svg().unwrap();
        assert!(
            saved.contains("<!-- Generator: Adobe Illustrator 28.0 -->"),
            "rest of file preserved"
        );
        assert!(saved.contains(".st0{fill:#E8A33C;}"));
        let e = Document::from_svg(&saved, "t", None).unwrap();
        assert_eq!(e.settings.fabric, "thin-cap");
        assert!(e.settings.hat_order);
        let sun2 = by_name(&e, "sun");
        assert_eq!(sun2.params.kind, Some(Kind::Satin));
        assert_eq!(sun2.params.spacing, Some(0.35));
        assert_eq!(sun2.color, [10, 20, 30]);
        assert_eq!(sun2.paint, [0xe8, 0xa3, 0x3c], "SVG paint untouched");
        assert_eq!(svg::name_words(&e.shapes[0].id), vec!["sun"], "order kept");
        // The circle's fill keeps its kind while its stroke stays skipped.
        let circle: Vec<&Shape> = e
            .shapes
            .iter()
            .filter(|s| {
                s.paint == [0xc9, 0x45, 0x2e] || (s.part == Part::Stroke && s.paint == [0, 0, 0])
            })
            .collect();
        assert_eq!(
            circle
                .iter()
                .find(|s| s.part == Part::Fill)
                .unwrap()
                .params
                .kind,
            Some(Kind::Fill)
        );
        assert_eq!(
            circle
                .iter()
                .find(|s| s.part == Part::Stroke)
                .unwrap()
                .params
                .kind,
            Some(Kind::Skip)
        );
        // Saving twice is stable.
        assert_eq!(e.to_svg().unwrap(), saved);
    }

    #[test]
    fn illustrator_style_escaped_ids_parse_after_save() {
        let mut d = Document::from_svg(ILLUSTRATOR, "t", None).unwrap();
        d.shapes[0].params.spacing = Some(0.4);
        let saved = d.to_svg().unwrap();
        // Simulate Illustrator re-exporting: it escapes '=' and '.' in ids.
        let reexported = saved.replace('=', "_x3D_").replace("0.4", "0_x2E_4");
        let reexported = reexported
            .replace("xmlns_x3D_", "xmlns=")
            .replace("version_x3D_", "version=");
        let fixed: String = fix_attr_eq(&reexported);
        let e = Document::from_svg(&fixed, "t", None).unwrap();
        assert_eq!(e.shapes[0].params.spacing, Some(0.4));
        assert_eq!(e.shapes[0].params.angle, Some(45.0));
    }

    /// Undo the over-eager '=' replacement outside of id values in the test above.
    fn fix_attr_eq(s: &str) -> String {
        let re = [
            "width",
            "height",
            "viewBox",
            "x",
            "y",
            "cx",
            "cy",
            "r",
            "d",
            "class",
            "fill",
            "stroke",
            "stroke-width",
            "id",
            "type",
            "encoding",
            SETTINGS_ATTR,
            OLD_SETTINGS_ATTR,
        ];
        let mut out = s.to_string();
        for a in re {
            out = out.replace(&format!(" {a}_x3D_\""), &format!(" {a}=\""));
        }
        out.replace("<?xml version_x3D_", "<?xml version=")
            .replace("encoding_x3D_", "encoding=")
    }

    #[test]
    fn delete_removes_element_or_skips_part() {
        let mut d = Document::from_svg(ILLUSTRATOR, "t", None).unwrap();
        let sun = d.shapes.iter().position(|s| s.id == "sun").unwrap();
        d.delete(sun).unwrap();
        assert!(!d.xml.contains("id=\"sun\""));
        let stroke = d
            .shapes
            .iter()
            .position(|s| s.part == Part::Stroke && s.paint == [0, 0, 0])
            .unwrap();
        d.delete(stroke).unwrap();
        d.sync().unwrap();
        assert_eq!(d.shapes.len(), 3);
        assert!(d.shapes.iter().all(|s| s.paint != [0, 0, 0]));
    }

    #[test]
    fn add_svg_places_and_scales_in_mm() {
        let mut d = Document::from_svg(ILLUSTRATOR, "t", None).unwrap();
        let star = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10">
            <polygon id="star satin" points="5,0 6,4 10,4 7,6 8,10 5,7 2,10 3,6 0,4 4,4" fill="#ff0"/></svg>"##;
        let place = Placement {
            center_mm: Some((10.0, -5.0)),
            width_mm: Some(12.0),
            height_mm: None,
        };
        let new = d.add_svg(star, place).unwrap();
        assert_eq!(new.len(), 1);
        let s = &d.shapes[new[0]];
        assert_eq!(
            s.params.kind,
            Some(Kind::Satin),
            "settings in the added SVG's ids apply"
        );
        let b = svg::shapes_bounds(std::slice::from_ref(s));
        assert!((b.width() - 120.0).abs() < 0.5, "12 mm wide: {}", b.width());
        assert!(
            (b.center().x - 100.0).abs() < 0.5 && (b.center().y + 50.0).abs() < 0.5,
            "at (10, -5) mm: {:?}",
            b.center()
        );
        // Survives a save/load cycle in place.
        let saved = d.to_svg().unwrap();
        let mut e = Document::from_svg(&saved, "t", None).unwrap();
        e.offset = d.offset;
        e.import(&HashMap::new()).unwrap();
        let s2 = e
            .shapes
            .iter()
            .find(|x| svg::name_words(&x.id) == vec!["star"])
            .unwrap();
        let b2 = svg::shapes_bounds(std::slice::from_ref(s2));
        assert!((b2.center().x - b.center().x).abs() < 0.5);
    }

    /// A design ZigZag saved, placed in another: what was made by hand is
    /// still there, and it's sewn just as it is when it's opened.
    #[test]
    fn a_placed_zigzag_design_keeps_what_was_made_by_hand() {
        use crate::stitch::satin_guides::Bead;
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="60mm" viewBox="0 0 100 60">
            <rect id="hand" x="5" y="5" width="20" height="10" fill="#0a0"/>
            <rect id="bloated" x="30" y="5" width="20" height="10" fill="#a00"/>
            <rect id="rounded" x="55" y="5" width="20" height="10" fill="#00a"/>
            <rect id="guided_satin" x="5" y="25" width="6" height="25" fill="#aa0"/></svg>"##;
        let at = |d: &Document, name: &str| {
            d.shapes.iter().position(|s| s.id.starts_with(name)).unwrap_or_else(|| panic!("no {name}"))
        };
        let mut d = Document::from_svg(svg, "t", None).unwrap();
        let effect = crate::distort::Effect::PuckerBloat { amount: 40.0 };
        let i = at(&d, "bloated");
        d.set_effect(&[i], &effect, Across::Each).unwrap();
        let i = at(&d, "rounded");
        d.round_corners(&[i], 20.0, crate::bezier::CornerKind::Round, &[]).unwrap();
        let i = at(&d, "guided");
        d.prepare_satin_path(i).unwrap();
        let mut g = d.shapes[i].satin_guides.clone().unwrap();
        let c = svg::shapes_bounds(&d.shapes[i..=i]).center();
        g.add(false, [P::new(c.x - 40.0, c.y - 20.0), P::new(c.x + 40.0, c.y + 20.0)].map(Bead::free));
        d.set_satin_guides(i, g).unwrap();
        let arched = TextSpec { text: "ABC".into(), size_mm: 6.0, arc_mm: 20.0, ..TextSpec::default() };
        d.add_lettering(&arched, (20.0, 10.0)).unwrap();
        let group = d.group(&[at(&d, "bloated"), at(&d, "rounded")]).unwrap();
        d.rename_group(&group, "Sam & Ada's").unwrap();
        let i = at(&d, "hand");
        let mut own = d.plan().shape_stitches(i);
        own[0][1] = own[0][1] + P::new(10.0, 0.0);
        let own = crate::edited::Stitches::at_origin(&own, d.shapes[i].origin);
        d.set_stitches(i, own);
        let saved = d.to_svg().unwrap();
        let opened = Document::from_svg(&saved, "t", None).unwrap();

        let has_it_all = |d: &Document, new: &[usize]| {
            let one = |name: &str| *new.iter().find(|&&i| d.shapes[i].id.starts_with(name)).unwrap();
            assert_eq!(new.len(), opened.shapes.len());
            assert!(d.shapes[one("hand")].stitches.is_some());
            assert_eq!(d.live_effect(one("bloated")), Some(effect.clone()));
            assert!(d.live_corners(one("rounded")).unwrap().radii.iter().flatten().any(|r| *r > 0.0));
            assert_eq!(d.shapes[one("guided")].satin_guides.as_ref().unwrap().angle_lines.len(), 1);
            let group = &d.shapes[one("bloated")].groups[0];
            assert_eq!(d.group_name(group), Some("Sam & Ada's"));
            let text = *new.iter().find(|&&i| d.lettering(i).is_some()).unwrap();
            assert!((d.lettering(text).unwrap().arc_mm - 20.0).abs() < 0.01);
        };
        // In a design with an arc and a "hand" of its own.
        let mut host = Document::from_svg(svg, "host", None).unwrap();
        host.add_lettering(&TextSpec { arc_mm: 50.0, ..arched.clone() }, (0.0, 0.0)).unwrap();
        let there = host.shapes.len();
        for center_mm in [None, Some((10.0, -5.0))] {
            let new = host.add_svg(&saved, Placement { center_mm, ..Default::default() }).unwrap();
            has_it_all(&host, &new);
            let placed: Vec<Shape> = new.iter().map(|&i| host.shapes[i].clone()).collect();
            let (x, y) = center_mm.unwrap_or_default();
            let c = svg::shapes_bounds(&placed).center();
            assert!(c.dist(P::new(x * 10.0, y * 10.0)) < 3.0, "{c:?}");
        }
        let host = Document::from_svg(&host.to_svg().unwrap(), "host", None).unwrap();
        assert_eq!(host.shapes.len(), there + 2 * opened.shapes.len());

        // The edited stitches are sewn point for point, the rest planned as
        // it is there.
        let sewn = |d: &Document| {
            let plan = d.plan();
            let hand = &plan.blocks[0].runs[0].pts;
            let from: Vec<P> = hand.iter().map(|&p| p - hand[0]).collect();
            (from, plan.blocks.iter().map(|b| (b.color, b.runs.len())).collect::<Vec<_>>())
        };
        let mut alone = Document::empty();
        let new = alone.add_svg(&saved, Placement::default()).unwrap();
        has_it_all(&alone, &new);
        let (placed, was) = (sewn(&alone), sewn(&opened));
        assert_eq!(placed.1, was.1);
        assert_eq!(placed.0.len(), was.0.len());
        assert!(placed.0.iter().zip(&was.0).all(|(a, b)| a.dist(*b) < 0.01));
        // Made bigger, it's all still there.
        let mut big = Document::empty();
        let wide = Placement { width_mm: Some(150.0), ..Default::default() };
        let new = big.add_svg(&saved, wide).unwrap();
        let edited = big.shapes.iter().any(|s| s.stitches.is_some());
        assert!(edited);
        assert_eq!(new.len(), opened.shapes.len());
        let w = svg::shapes_bounds(&big.shapes).width();
        assert!((w - 1500.0).abs() < 5.0, "{w}");
    }

    /// A design moved off the middle of the hoop is there when it's opened
    /// again, on ZigZag's canvas or a drawing's own; artwork from elsewhere
    /// is centered, and so is what's placed.
    #[test]
    fn a_moved_design_reopens_where_it_was() {
        let center = |d: &Document| svg::shapes_bounds(&d.shapes).center();
        let art = r##"<svg xmlns="http://www.w3.org/2000/svg" width="80mm" height="50mm" viewBox="0 0 160 100"><rect id="box" x="100" y="10" width="40" height="20" fill="#0a0"/></svg>"##;
        let foreign = Document::from_svg(art, "t", None).unwrap();
        let mut native = Document::empty();
        native.add_svg(art, Placement::default()).unwrap();
        for mut d in [foreign, native] {
            assert!(center(&d).len() < 0.5);
            assert!(!d.to_svg().unwrap().contains(HOOP_ORIGIN), "in the middle: nothing to say");
            d.settings.guides.push(Guide { origin: P::new(120.0, 40.0), angle: 90.0 });
            for by in [P::new(200.0, -50.0), P::new(-30.0, 7.0), P::new(-170.0, 43.0)] {
                d.transform(&[0], crate::geom::translation(by)).unwrap();
                let at = center(&d);
                let saved = d.to_svg().unwrap();
                for _ in 0..2 {
                    d = Document::from_svg(&d.to_svg().unwrap(), "t", None).unwrap();
                    assert!(center(&d).dist(at) < 0.1, "{:?} was {at:?}", center(&d));
                    assert_eq!(d.settings.guides[0].origin, P::new(120.0, 40.0));
                }
                let mut back = Document::from_svg(&d.to_recovery_svg().unwrap(), "t", None).unwrap();
                back.resolve_recovery_sources(|_| bail!("no pictures")).unwrap();
                assert!(center(&back).dist(at) < 0.1);
                assert_eq!(back.settings.guides, d.settings.guides);
                let mut host = Document::empty();
                host.add_svg(&saved, Placement::default()).unwrap();
                assert!(center(&host).len() < 1.0, "placed in the middle");
            }
        }
        // Saved by a version that didn't say: in the middle, as before.
        let mut d = Document::from_svg(art, "t", None).unwrap();
        d.transform(&[0], crate::geom::translation(P::new(200.0, 0.0))).unwrap();
        let old = d.to_svg().unwrap().replace(HOOP_ORIGIN, "data-other");
        assert!(center(&Document::from_svg(&old, "t", None).unwrap()).len() < 0.5);
    }

    /// Text on a path from another program is placed as it's opened, the
    /// path linked with `href` or `xlink:href`, each on its own path.
    #[test]
    fn text_on_a_path_is_placed_as_its_opened() {
        let svg = |link: &str, path: &str| {
            format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="100mm" height="60mm" viewBox="0 0 100 60">
                <defs><path id="curve" d="{path}"/></defs>
                <text font-family="{}" font-size="8" fill="#123456"><textPath {link}="#curve">Around</textPath></text></svg>"##,
                TextSpec::default().font
            )
        };
        let mut d = Document::empty();
        for (link, path) in [("href", "M10 50 A40 40 0 0 1 90 50"), ("xlink:href", "M10 10 L10 55")] {
            let art = svg(link, path);
            let opened = svg::shapes_bounds(&Document::from_svg(&art, "t", None).unwrap().shapes);
            assert!(opened.width() > 10.0, "{opened:?}");
            let new = d.add_svg(&art, Placement::default()).unwrap();
            assert_eq!(new.len(), 1, "{link}");
            let placed = svg::shapes_bounds(&d.shapes[new[0]..=new[0]]);
            assert!(
                (placed.width() - opened.width()).abs() < 1.0 && (placed.height() - opened.height()).abs() < 1.0,
                "{link}: {placed:?} {opened:?}"
            );
        }
        let again = Document::from_svg(&d.to_svg().unwrap(), "t", None).unwrap();
        assert_eq!(again.shapes.len(), 2);
    }

    /// A file with its attributes in single quotes, and an apostrophe in a
    /// name: whatever is written into it, it can be read again.
    #[test]
    fn names_with_apostrophes_go_in_single_quotes() {
        let svg = "<svg xmlns='http://www.w3.org/2000/svg' width='60mm' height='40mm' viewBox='0 0 60 40'>\
            <g id='sam&apos;s'><rect id='ada&apos;s_fill' x='5' y='5' width='20' height='10' fill='#0a0'/></g>\
            <rect id='other' x='30' y='5' width='20' height='10' style='fill:#a00;font-family:&apos;A&apos;'/></svg>";
        let mut d = Document::from_svg(svg, "t", None).unwrap();
        assert_eq!(d.shapes[0].id, "ada's_fill");
        d.shapes[0].color = [1, 2, 3];
        d.shapes[0].params.spacing = Some(0.5);
        d.shapes[1].color = [4, 5, 6];
        d.sync().unwrap();
        d.rename(1, "bo's").unwrap();
        d.sync().unwrap();
        let copies = d.duplicate(&[0], P::new(20.0, 20.0)).unwrap();
        d.rename_group("sam's", "Kim's").unwrap();
        let g = d.group(&[1, copies[0]]).unwrap();
        d.rename_group(&g, "Lee's").unwrap();
        d.add_svg(svg, Placement::default()).unwrap();
        let again = Document::from_svg(&d.to_svg().unwrap(), "t", None).unwrap();
        assert_eq!(again.shapes.len(), 5);
        assert_eq!(again.shapes[0].color, [1, 2, 3]);
        let named = |name: &str| again.shapes.iter().any(|s| s.id.contains(name));
        assert!(named("ada's") && named("bo's"));
        let mut groups: Vec<_> = again.shapes.iter().flat_map(|s| &s.groups).filter_map(|g| again.group_name(g)).collect();
        groups.sort();
        groups.dedup();
        assert_eq!(groups, ["Kim's", "Lee's"]);
    }

    /// Whatever is added to a file goes inside its `<svg>`, however the tag
    /// is closed.
    #[test]
    fn a_file_can_be_added_to_however_it_closes() {
        let art = r##"<svg xmlns="http://www.w3.org/2000/svg" width="10mm" height="10mm" viewBox="0 0 10 10"><rect width="9" height="9" fill="#00f"/></svg>"##;
        let root = r##"xmlns="http://www.w3.org/2000/svg" width="60mm" height="40mm" viewBox="0 0 60 40""##;
        let rect = r##"rect id="box" x="5" y="5" width="20" height="10" fill="#0a0"/>"##;
        for svg in [
            format!("<svg {root}><{rect}</svg>\n"),
            format!("<svg {root}><{rect}</svg >"),
            format!("<svg {root}><{rect}</svg\n>\n"),
            format!("<svg {root}><{rect}</svg><!-- was </svg> -->"),
            format!("<svg:svg {}><svg:{rect}</svg:svg>", root.replace("xmlns", "xmlns:svg")),
            format!("<svg {root}/>"),
        ] {
            let mut d = Document::from_svg(&svg, "t", None).unwrap();
            let mut n = d.shapes.len();
            let mut more = |d: &Document, what: &str| {
                n += 1;
                assert_eq!(d.shapes.len(), n, "{what}: {svg}");
            };
            d.add_svg(art, Placement::default()).unwrap();
            more(&d, "placed");
            let copy = d.copy(&[0]).unwrap();
            d.paste(&copy, P::new(10.0, 10.0)).unwrap();
            more(&d, "pasted");
            d.add_lettering(&TextSpec { text: "A".into(), ..TextSpec::default() }, (0.0, 0.0)).unwrap();
            more(&d, "text");
            d.add_drawing_path(&crate::bezier::from_svg_d("M0 0 L90 0 L0 90 Z"), [0, 0, 0], Kind::Fill).unwrap();
            more(&d, "drawn");
            let again = Document::from_svg(&d.to_svg().unwrap(), "t", None).unwrap();
            assert_eq!(again.shapes.len(), d.shapes.len(), "{svg}");
        }
    }

    /// A two-color machine file: a red zigzag 10 mm wide and a blue line.
    fn sample_design() -> crate::design::Design {
        use crate::design::{Block, Design, Run};
        let run = |pts: &[(f64, f64)]| Run {
            pts: pts.iter().map(|&(x, y)| P::new(x, y)).collect(),
            trim_before: true,
        };
        Design {
            name: "badge".into(),
            blocks: vec![
                Block {
                    color: [237, 23, 31],
                    runs: vec![run(&[
                        (-50.0, 0.0),
                        (-25.0, 20.0),
                        (0.0, 0.0),
                        (25.0, 20.0),
                        (50.0, 0.0),
                    ])],
                },
                Block {
                    color: [10, 85, 163],
                    runs: vec![run(&[(-50.0, 40.0), (0.0, 40.0), (50.0, 40.0)])],
                },
            ],
            ..Design::default()
        }
    }

    fn sample_pes() -> Vec<u8> {
        crate::formats::pes::write_pes(&sample_design()).unwrap()
    }

    #[test]
    fn a_whole_machine_file_pasted_into_a_new_document_keeps_short_stitches() {
        use crate::formats::{dst, more, pes};
        let mut design = sample_design();
        // Two successive 0.1 mm movements, shorter than a blank document's
        // default. Keeping just the objects and their colors loses stitches.
        let pts = &mut design.blocks[0].runs[0].pts;
        pts.insert(1, P::new(-49.0, 0.0));
        pts.insert(2, P::new(-48.0, 0.0));
        for (ext, bytes) in [
            ("pes", pes::write_pes(&design).unwrap()),
            ("pec", pes::write_pec_file(&design)),
            ("dst", dst::write_dst(&design)),
            ("exp", more::write_exp(&design)),
            ("jef", more::write_jef(&design)),
            ("vp3", more::write_vp3(&design).unwrap()),
        ] {
            let path = std::env::temp_dir().join(format!("zigzag-copy-{}.{ext}", std::process::id()));
            std::fs::write(&path, bytes).unwrap();
            let mut from = Document::open(&path).unwrap();
            std::fs::remove_file(path).unwrap();
            assert_eq!(from.shapes.len(), 2, "{ext}");
            let count = from.plan().stitch_count();
            let copied = from.copy(&[0, 1]).unwrap();
            let mut to = Document::empty();
            let added = to.paste(&copied, P::new(30., 30.)).unwrap();
            assert_eq!(added.len(), 2, "{ext}");
            for (i, j) in added.into_iter().enumerate() {
                assert_eq!(from.shapes[i].color, to.shapes[j].color, "{ext}");
                assert_eq!(from.original_thread(i), to.original_thread(j), "{ext}");
            }
            assert_eq!(to.plan().stitch_count(), count, "{ext}");
            let saved = Document::from_svg(&to.to_svg().unwrap(), "saved", None).unwrap();
            assert_eq!(saved.plan().stitch_count(), count, "{ext}");

            let mut partial = Document::empty();
            partial.paste(&from.copy(&[0]).unwrap(), P::default()).unwrap();
            assert_eq!(partial.settings.min_stitch_mm, DEFAULT_MIN_STITCH_MM);
            partial.paste(&copied, P::default()).unwrap();
            assert_eq!(partial.settings.min_stitch_mm, DEFAULT_MIN_STITCH_MM);
            let mut custom = Document::empty();
            custom.settings.min_stitch_mm = 0.5;
            custom.paste(&copied, P::default()).unwrap();
            assert_eq!(custom.settings.min_stitch_mm, 0.5);
        }
    }

    #[test]
    fn a_placed_stitch_file_keeps_its_size_and_is_one_group_named_for_it() {
        let mut d = Document::from_svg(ILLUSTRATOR, "t", None).unwrap();
        let first: Vec<usize> = d.shapes.iter().map(|s| s.uid).collect();
        let place = Placement {
            center_mm: Some((5.0, -10.0)),
            ..Placement::default()
        };
        let new = d
            .place_stitch_file(&sample_pes(), "pes", "Red Cross Logo", place)
            .unwrap();
        assert_eq!(new.len(), 2, "one object per run");
        assert_eq!(
            d.shapes[..first.len()]
                .iter()
                .map(|s| s.uid)
                .collect::<Vec<_>>(),
            first,
            "what was there stays, sewn first"
        );
        let added: Vec<Shape> = new.iter().map(|&i| d.shapes[i].clone()).collect();
        let group = added[0].groups.first().cloned().expect("in a group");
        for s in &added {
            assert_eq!(s.params.kind, Some(Kind::Manual));
            assert_eq!(
                s.groups.first(),
                Some(&group),
                "one group, outermost: {:?}",
                s.groups
            );
        }
        // "Cross" is a stitch type: it can't be in the id, but it's in the name.
        assert_eq!(svg::name_words(&group), ["Red", "Logo"]);
        assert_eq!(d.group_name(&group), Some("Red Cross Logo"));
        assert_eq!(
            added.iter().map(|s| s.color).collect::<Vec<_>>(),
            [[237, 23, 31], [10, 85, 163]]
        );
        let b = svg::shapes_bounds(&added);
        assert!((b.width() - 100.0).abs() < 0.5, "10 mm wide: {}", b.width());
        assert!((b.height() - 40.0).abs() < 0.5, "4 mm high: {}", b.height());
        assert!(
            (b.center().x - 50.0).abs() < 0.5 && (b.center().y + 100.0).abs() < 0.5,
            "at (5, -10) mm: {:?}",
            b.center()
        );
        // The name is saved with the design.
        let again = Document::from_svg(&d.to_svg().unwrap(), "t", None).unwrap();
        assert_eq!(again.group_name(&group), Some("Red Cross Logo"));
    }

    #[test]
    fn placing_a_file_twice_makes_two_groups_both_named_for_it() {
        let mut d = Document::empty();
        let a = d
            .place_stitch_file(&sample_pes(), "pes", "Fun Run 5k", Placement::default())
            .unwrap();
        let b = d
            .place_stitch_file(&sample_pes(), "pes", "Fun Run 5k", Placement::default())
            .unwrap();
        let group = |i: usize| d.shapes[i].groups.first().cloned().unwrap();
        assert_ne!(group(a[0]), group(b[0]));
        for g in [group(a[0]), group(b[0])] {
            assert_eq!(d.group_name(&g), Some("Fun Run 5k"), "{g}");
        }
    }

    #[test]
    fn renaming_or_copying_a_placed_group_keeps_its_name_whole() {
        let mut d = Document::empty();
        let new = d
            .place_stitch_file(&sample_pes(), "pes", "Red Cross Logo", Placement::default())
            .unwrap();
        let g = d.shapes[new[0]].groups[0].clone();
        let renamed = d.rename_group(&g, "Fun Run 5k").unwrap();
        assert_eq!(d.group_name(&renamed), Some("Fun Run 5k"));
        let members: Vec<usize> = (0..d.shapes.len())
            .filter(|&i| d.shapes[i].groups.first() == Some(&renamed))
            .collect();
        let copies = d.duplicate(&members, P::new(50.0, 0.0)).unwrap();
        let copy = d.shapes[copies[0]].groups[0].clone();
        assert_ne!(copy, renamed);
        assert_eq!(d.group_name(&copy), Some("Fun Run 5k"));
    }

    #[test]
    fn illustrators_data_name_is_left_to_the_id() {
        // Illustrator writes the layer's name, settings and all, beside the
        // id it makes of it: the name is still the id's words.
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">
          <g id="Face_fill_angle_x3D_45" data-name="Face fill angle=45">
            <rect x="0" y="0" width="40" height="40" fill="#f80"/>
            <rect x="50" y="0" width="40" height="40" fill="#08f"/>
          </g>
        </svg>"##;
        let d = Document::from_svg(svg, "t", None).unwrap();
        let g = d.shapes[0].groups[0].clone();
        assert_eq!(d.group_name(&g), None);
        assert_eq!(svg::name_words(&g), ["Face"]);
        // And a placed file's name goes in ZigZag's own attribute.
        let mut d = Document::empty();
        d.place_stitch_file(&sample_pes(), "pes", "Red Cross Logo", Placement::default())
            .unwrap();
        let xml = d.to_svg().unwrap();
        assert!(
            xml.contains(r#"data-zigzag-name="Red Cross Logo""#),
            "{xml}"
        );
        assert!(!xml.contains("data-name="), "{xml}");
    }

    #[test]
    fn a_placed_file_of_one_run_is_one_object_called_what_the_file_is() {
        use crate::design::{Block, Design, Run};
        let one = crate::formats::dst::write_dst(&Design {
            name: "line".into(),
            blocks: vec![Block {
                color: [10, 85, 163],
                runs: vec![Run {
                    pts: vec![P::new(-50.0, 0.0), P::new(0.0, 20.0), P::new(50.0, 0.0)],
                    trim_before: true,
                }],
            }],
            ..Design::default()
        });
        let mut d = Document::empty();
        let new = d
            .place_stitch_file(&one, "dst", "Red Cross Logo", Placement::default())
            .unwrap();
        assert_eq!(new.len(), 1);
        assert_eq!(d.shapes[new[0]].params.kind, Some(Kind::Manual));
        assert_eq!(d.object_names()[new[0]], "Red Cross Logo");
        // Placed twice, the second is told apart.
        let again = d
            .place_stitch_file(&one, "dst", "Red Cross Logo", Placement::default())
            .unwrap();
        let names = d.object_names();
        assert_ne!(names[new[0]], names[again[0]]);
        assert!(names[again[0]].starts_with("Red Cross Logo"), "{names:?}");
    }

    #[test]
    fn a_named_group_pasted_into_another_document_keeps_its_name() {
        let mut from = Document::empty();
        let new = from
            .place_stitch_file(&sample_pes(), "pes", "Fun Run 5k", Placement::default())
            .unwrap();
        let copied = from.copy(&new).unwrap();
        let mut to = Document::empty();
        let pasted = to.paste(&copied, P::default()).unwrap();
        let g = to.shapes[pasted[0]].groups[0].clone();
        assert_eq!(to.group_name(&g), Some("Fun Run 5k"));
    }

    #[test]
    fn placed_stitches_export_at_the_same_needle_points() {
        // Each needle point once, and where the design sits in the hoop
        // aside (exports add lock stitches on points already there).
        let pts = |bytes: &[u8]| -> Vec<(i64, i64)> {
            let f = crate::formats::read::read_stitch_file(bytes, "pes").unwrap();
            let all: Vec<P> = f
                .blocks
                .iter()
                .flat_map(|b| b.runs.iter().flatten().copied())
                .collect();
            let mut b = crate::geom::Bounds::empty();
            for p in &all {
                b.add(*p);
            }
            let mut out: Vec<(i64, i64)> = all
                .iter()
                .map(|p| {
                    (
                        (p.x - b.min.x).round() as i64,
                        (p.y - b.min.y).round() as i64,
                    )
                })
                .collect();
            out.sort();
            out.dedup();
            out
        };
        let pes = sample_pes();
        let mut d = Document::empty();
        d.place_stitch_file(&pes, "pes", "badge", Placement::default())
            .unwrap();
        let out = crate::formats::pes::write_pes(&d.plan()).unwrap();
        assert_eq!(pts(&pes), pts(&out));
    }

    #[test]
    fn place_file_reads_the_file_by_its_extension() {
        let dir = std::env::temp_dir().join(format!("zigzag-place-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut d = Document::empty();
        for (ext, bytes) in [
            ("pes", sample_pes()),
            ("vp3", crate::formats::more::write_vp3(&sample_design()).unwrap()),
        ] {
            let path = dir.join(format!("tulip.{ext}"));
            std::fs::write(&path, bytes).unwrap();
            let new = d.place_file(&path, Placement::default()).unwrap();
            assert_eq!(new.len(), 2, "{ext}");
            assert_eq!(
                d.group_name(&d.shapes[new[0]].groups[0]),
                Some("tulip"),
                "{ext}"
            );
        }
        let art = dir.join("dot.svg");
        std::fs::write(
            &art,
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><circle id="dot" cx="5" cy="5" r="4" fill="#0a0"/></svg>"##,
        )
        .unwrap();
        assert_eq!(d.place_file(&art, Placement::default()).unwrap().len(), 1);
        let junk = dir.join("junk.pes");
        std::fs::write(&junk, b"not a pes").unwrap();
        assert!(d.place_file(&junk, Placement::default()).is_err());
        assert_eq!(d.shapes.len(), 5, "a file that can't be read adds nothing");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_placed_files_name_never_becomes_stitch_settings() {
        assert_eq!(placed_group_id("rose satin"), "rose");
        assert_eq!(placed_group_id("Rose-Badge v2"), "Rose_Badge_v2");
        assert_eq!(placed_group_id("2024 logo"), "placed_2024_logo");
        assert_eq!(placed_group_id("fill"), "placed");
        assert_eq!(placed_group_id(""), "placed");
    }

    #[test]
    fn empty_document_uses_mm_around_hoop_center() {
        let mut d = Document::empty();
        assert!(d.shapes.is_empty());
        let dot = r#"<svg xmlns="http://www.w3.org/2000/svg" width="10mm" height="10mm" viewBox="0 0 10 10"><circle cx="5" cy="5" r="5" fill="red"/></svg>"#;
        let new = d
            .add_svg(
                dot,
                Placement {
                    center_mm: Some((-20.0, 0.0)),
                    ..Default::default()
                },
            )
            .unwrap();
        let b = svg::shapes_bounds(&d.shapes[new[0]..=new[0]]);
        assert!(
            (b.width() - 100.0).abs() < 1.0,
            "keeps its 10 mm size: {}",
            b.width()
        );
        assert!((b.center().x + 200.0).abs() < 1.0);
        assert!(d.to_svg().unwrap().contains("data-zigzag="));
    }

    #[test]
    fn whats_added_on_the_hoop_is_saved_on_the_canvas() {
        // A square in the middle of the hoop is in the middle of the saved
        // canvas, as a browser or Illustrator draws it (it was saved round
        // the canvas's top-left corner).
        let mut d = Document::empty();
        let sq = r##"<svg xmlns="http://www.w3.org/2000/svg" width="10mm" height="10mm" viewBox="0 0 10 10"><rect id="sq" width="10" height="10" fill="#f00"/></svg>"##;
        let new = d.add_svg(sq, Placement::default()).unwrap();
        let b = svg::shapes_bounds(&d.shapes[new[0]..=new[0]]);
        assert!(
            b.center().len() < 0.5,
            "in the middle of the hoop: {:?}",
            b.center()
        );
        let saved = d.to_svg().unwrap();
        let tree = svg::parse_tree(saved.as_bytes()).unwrap();
        let px = tree.root().abs_bounding_box().unwrap();
        let (w, h) = (tree.size().width(), tree.size().height());
        let mid = |a: f32, b: f32| (a + b) / 2.0;
        assert!(
            (mid(px.left(), px.right()) - w / 2.0).abs() < 0.5
                && (mid(px.top(), px.bottom()) - h / 2.0).abs() < 0.5,
            "in the middle of the {w}x{h} canvas: {px:?}\n{saved}"
        );
        // And it opens where it was.
        let again = Document::from_svg(&saved, "t", None).unwrap();
        let b2 = svg::shapes_bounds(&again.shapes);
        assert!((b2.width() - b.width()).abs() < 0.5);
    }

    /// Where a saved drawing's shapes are, as other apps draw it: its
    /// middle relative to the canvas's middle (px), and the canvas's size.
    fn as_drawn(saved: &str) -> ((f32, f32), (f32, f32)) {
        let tree = svg::parse_tree(saved.as_bytes()).unwrap();
        let px = tree.root().abs_bounding_box().unwrap();
        let (w, h) = (tree.size().width(), tree.size().height());
        (
            (
                (px.left() + px.right()) / 2.0 - w / 2.0,
                (px.top() + px.bottom()) / 2.0 - h / 2.0,
            ),
            (w, h),
        )
    }

    #[test]
    fn the_canvas_follows_the_hoop_and_nothing_moves_on_it() {
        let mut d = Document::empty();
        let sq = r##"<svg xmlns="http://www.w3.org/2000/svg" width="10mm" height="10mm" viewBox="0 0 10 10"><rect id="sq" width="10" height="10" fill="#f00"/></svg>"##;
        let place = Placement {
            center_mm: Some((20.0, -30.0)),
            ..Placement::default()
        };
        let new = d.add_svg(sq, place).unwrap();
        let on_hoop = svg::shapes_bounds(&d.shapes[new[0]..=new[0]]);
        d.settings.hoop = (130.0, 180.0);
        d.sync().unwrap();
        let saved = d.to_svg().unwrap();
        assert!(
            saved.contains(r#"width="130mm" height="180mm" viewBox="-65 -90 130 180""#),
            "{saved}"
        );
        // Still 20 mm right of and 30 mm above the hoop's middle: in ZigZag,
        // and as other apps draw the canvas (3.78 px a mm).
        let b = svg::shapes_bounds(&d.shapes[new[0]..=new[0]]);
        assert!(
            (b.center() - on_hoop.center()).len() < 0.5,
            "{:?} → {:?}",
            on_hoop.center(),
            b.center()
        );
        let ((dx, dy), (w, h)) = as_drawn(&saved);
        let px_mm = 96.0 / 25.4;
        assert!(
            (w - 130.0 * px_mm).abs() < 0.5 && (h - 180.0 * px_mm).abs() < 0.5,
            "{w}x{h}"
        );
        assert!(
            (dx - 20.0 * px_mm).abs() < 0.5 && (dy + 30.0 * px_mm).abs() < 0.5,
            "({dx}, {dy}) px from the middle"
        );
        // A smaller hoop, and back: the same.
        d.settings.hoop = (70.0, 70.0);
        d.sync().unwrap();
        assert!(d.to_svg().unwrap().contains(r#"viewBox="-35 -35 70 70""#));
        assert!(
            (svg::shapes_bounds(&d.shapes[new[0]..=new[0]]).center() - on_hoop.center()).len()
                < 0.5
        );
        // And it opens with its canvas the hoop it was saved for.
        let again = Document::from_svg(&d.to_svg().unwrap(), "t", None).unwrap();
        assert_eq!(again.settings.hoop, (70.0, 70.0));
    }

    #[test]
    fn a_drawings_own_canvas_stays_as_it_is() {
        // Illustrator's artboard (or Inkscape's page) isn't the hoop.
        let mut d = Document::from_svg(ILLUSTRATOR, "t", None).unwrap();
        let root = |x: &str| {
            let at = x.find("<svg").unwrap();
            x[at..at + x[at..].find('>').unwrap()].to_string()
        };
        let before = root(&d.xml);
        d.settings.hoop = (130.0, 180.0);
        d.sync().unwrap();
        let after = root(&d.to_svg().unwrap());
        for attr in ["width=\"50.8mm\"", "viewBox=\"0 0 144 144\""] {
            assert!(before.contains(attr) && after.contains(attr), "{after}");
        }
    }

    #[test]
    fn a_canvas_that_is_already_the_hoop_is_written_as_it_was() {
        let mut d = Document::empty();
        let before = d.to_svg().unwrap();
        d.sync().unwrap();
        assert_eq!(d.to_svg().unwrap(), before);
        assert!(before.contains(r#"width="100mm" height="100mm" viewBox="-50 -50 100 100""#));
    }

    #[test]
    fn preview_color_is_saved_with_the_design() {
        let mut d = Document::empty();
        assert!(
            !d.to_svg().unwrap().contains("cloth="),
            "the default isn't written"
        );
        d.settings.cloth = [0x1a, 0x2b, 0x3c];
        let out = d.to_svg().unwrap();
        assert!(out.contains("cloth=1a2b3c"), "{out}");
        let back = Document::from_svg(&out, "t", None).unwrap();
        assert_eq!(back.settings.cloth, [0x1a, 0x2b, 0x3c]);
    }

    #[test]
    fn preview_fabric_is_saved_and_never_changes_the_stitches() {
        const SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="30mm" viewBox="0 0 60 30" data-zigzag="fabric=knit overlaps=1 hat=0 hoop=100x100 blend=5 cloth=1a2b3c">
            <rect x="2" y="2" width="20" height="20" fill="#c00000"/>
            <path d="M30 5 h20" stroke="#0000c0" stroke-width="3" fill="none"/>
        </svg>"##;
        // A file from before there were preview fabrics: plain color, and
        // written back without one.
        let mut d = Document::from_svg(SVG, "t", None).unwrap();
        assert_eq!(d.settings.cloth_look, None);
        assert!(!d.to_svg().unwrap().contains("look="));
        let files = |d: &Document| {
            let plan = d.plan();
            (crate::formats::dst::write_dst(&plan), crate::formats::pes::write_pes(&plan).unwrap())
        };
        let (opt, plain) = (d.plan_options(), files(&d));
        for look in crate::cloth::Cloth::ALL {
            d.settings.cloth_look = Some(look);
            assert_eq!(format!("{:?}", d.plan_options()), format!("{opt:?}"));
            assert!(files(&d) == plain, "{look:?} changed the machine files");
            let out = d.to_svg().unwrap();
            let back = Document::from_svg(&out, "t", None).unwrap();
            assert_eq!(back.settings, d.settings, "{out}");
            assert_eq!(back.settings.fabric, "knit", "the stitches' fabric is its own setting");
        }
        // One a newer ZigZag added: plain color, the rest still read.
        let newer = SVG.replace("cloth=1a2b3c", "look=moonsilk cloth=1a2b3c");
        let d = Document::from_svg(&newer, "t", None).unwrap();
        assert_eq!((d.settings.cloth_look, d.settings.cloth), (None, [0x1a, 0x2b, 0x3c]));
    }

    #[test]
    fn the_hoop_is_saved_as_a_size_and_old_files_still_read() {
        let mut d = Document::empty();
        assert_eq!(d.settings.hoop, DEFAULT_HOOP);
        d.settings.hoop = (152.5, 220.0);
        let out = d.to_svg().unwrap();
        assert!(out.contains("hoop=152.5x220"), "{out}");
        let back = Document::from_svg(&out, "t", None).unwrap();
        assert_eq!(back.settings.hoop, (152.5, 220.0));
        // Up to 0.1.2 the hoop was its place in a list of three.
        for (old, size) in [
            ("0", (100.0, 100.0)),
            ("1", (70.0, 70.0)),
            ("2", (130.0, 180.0)),
            ("9", DEFAULT_HOOP),
            ("5x20000", DEFAULT_HOOP),
            ("junk", DEFAULT_HOOP),
        ] {
            let s = Settings::parse(&format!("fabric=standard hoop={old}"));
            assert_eq!(s.hoop, size, "hoop={old}");
        }
        assert_eq!(parse_hoop("130 × 180"), Some((130.0, 180.0)));
        assert_eq!(parse_hoop("130"), None);
    }

    #[test]
    fn the_hoops_shape_is_saved_where_its_size_doesnt_say_it() {
        use crate::hoop::{Hoop, HoopShape};
        let again = |s: &Settings| Settings::parse(&s.format());
        // Kept by 0.1.27: the shape is the hoop's own, and nothing more is
        // written for it.
        for (old, shape) in [
            ("hoop=115x115 hoop_preset=mighty-115x115", HoopShape::Rounded { radius: 17.0 }),
            ("hoop=145x145 hoop_preset=mighty-145x145", HoopShape::Rect),
            ("hoop=90x90 machine=bernina-e-16", HoopShape::Round),
            ("hoop=90x90", HoopShape::Rect),
            ("hoop=100x100 machine=brother-pr1055x", HoopShape::Rect),
            ("hoop=130x130 hoop_shape=star", HoopShape::Rect),
        ] {
            let s = Settings::parse(old);
            assert_eq!(s.hoop().shape, shape, "{old}");
            assert!(!s.format().contains("hoop_shape"), "{old}");
            assert_eq!(again(&s), s, "{old}");
        }
        // Two 100 mm hoops on one machine: which it's in is kept.
        let mut s = Settings::parse("hoop=130x180 machine=brother-pr1055x");
        let round = Hoop::new(100.0, 100.0, HoopShape::Round);
        s.set_hoop(round, None);
        assert!(s.format().contains("hoop=100x100") && s.format().contains("hoop_shape=round"));
        assert_eq!((again(&s).hoop(), &again(&s)), (round, &s));
        s.set_hoop(Hoop::rect(100.0, 100.0), None);
        assert!(!s.format().contains("hoop_shape"));
        // And a square typed in where the machine's is round, or its round
        // one when it's in no machine any more.
        let mut s = Settings::parse("hoop=90x90 machine=bernina-e-16");
        s.leave_machine();
        assert_eq!(again(&s).hoop().shape, HoopShape::Round);
        s.machine = Some("bernina-e-16".into());
        s.set_hoop(Hoop::rect(90.0, 90.0), None);
        assert_eq!(again(&s).hoop().shape, HoopShape::Rect);
    }

    #[test]
    fn the_machine_is_saved_as_a_label_only_when_one_is_chosen() {
        let mut d = Document::empty();
        assert_eq!(d.settings.machine, None);
        // No machine, no token: files written before stay as they were.
        assert!(!d.to_svg().unwrap().contains("machine="));
        let melco = crate::machine::profile::builtin_named("melco-summit").unwrap();
        melco.apply(&mut d.settings, false);
        let out = d.to_svg().unwrap();
        assert!(out.contains("hoop=410x393 machine=melco-summit"), "{out}");
        let back = Document::from_svg(&out, "t", None).unwrap();
        assert_eq!(back.settings, d.settings);
        // A machine this computer has no profile for is still the label,
        // and the hoop it chose is still the hoop.
        let s = Settings::parse("fabric=standard hoop=300x210 machine=shop-barudan");
        assert_eq!(s.machine.as_deref(), Some("shop-barudan"));
        assert_eq!(s.hoop, (300.0, 210.0));
        // Not a name a file can hold: no machine.
        assert_eq!(Settings::parse("machine=Bad_Name").machine, None);
    }

    #[test]
    fn the_machine_speed_is_saved_when_it_is_not_the_usual() {
        let mut d = Document::empty();
        assert!(!d.to_svg().unwrap().contains("spm="));
        d.settings.spm = Some(650.0);
        let out = d.to_svg().unwrap();
        assert!(out.contains("spm=650"), "{out}");
        assert_eq!(Document::from_svg(&out, "t", None).unwrap().settings.spm, Some(650.0));
        assert_eq!(Settings::parse("spm=5").spm, Some(*SPM.start()));
        assert_eq!(Settings::parse("spm=nope").spm, None);
    }

    #[test]
    fn the_shortest_stitch_and_the_locks_are_saved_when_they_are_not_the_usual() {
        use crate::formats::LockStyle;
        let mut d = Document::empty();
        let out = d.to_svg().unwrap();
        assert!(!out.contains("minst=") && !out.contains("lock="), "{out}");
        // (The usual shortest stitch is kept to in the file too.)
        assert_eq!(
            d.settings.export_options(),
            crate::formats::ExportOptions { min_stitch: DEFAULT_MIN_STITCH_MM * 10.0, ..Default::default() }
        );
        d.settings.min_stitch_mm = 0.4;
        d.settings.lock = Lock::new(LockStyle::Triangle, 0.5, 3);
        let out = d.to_svg().unwrap();
        assert!(out.contains("minst=0.4 lock=triangle:0.5:3"), "{out}");
        let back = Document::from_svg(&out, "t", None).unwrap();
        assert_eq!(back.settings, d.settings);
        assert_eq!(back.settings.export_options().min_stitch, 4.0);
        assert!(back.plan_options().min_stitch < 4.0 && back.plan_options().min_stitch > 3.99);
        // How narrow a satin may be is the person's now (Settings ›
        // Checks): an older file that says is read as any other.
        assert!(!out.contains("narrowsatin="), "{out}");
        assert_eq!(Settings::parse("narrowsatin=0.8 minst=0.4").min_stitch_mm, 0.4);
        // Out of range is brought in; nonsense is the usual.
        let s = Settings::parse("minst=30 lock=knot");
        assert_eq!((s.min_stitch_mm, s.lock), (1.0, Lock::default()));
        assert_eq!(Settings::parse("lock=none").lock.style, LockStyle::None);
    }

    #[test]
    fn a_shortest_stitch_holds_through_the_plan_and_the_file() {
        // Fills (0.25 mm rows), a satin that narrows to nothing, objects a
        // short hop apart: all sources of stitches under 0.4 mm.
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="60mm" viewBox="0 0 60 60">
            <circle cx="15" cy="15" r="10" fill="#203040"/>
            <rect id="fill_a_x3D_45" x="30" y="5" width="12" height="12" fill="#203040"/>
            <rect x="42.5" y="5" width="12" height="12" fill="#203040"/>
            <path id="satin" d="M10 40 Q30 30 50 40 Q30 50 10 40 Z" fill="#203040"/>
            <path d="M5 55 L55 55" fill="none" stroke="#203040" stroke-width="0.3"/>
        </svg>"##;
        let mut doc = Document::from_svg(svg, "t", None).unwrap();
        let shortest = |doc: &Document| {
            let d = doc.plan();
            let plan = d
                .blocks
                .iter()
                .flat_map(|b| &b.runs)
                .flat_map(|r| r.pts.windows(2).map(|w| w[0].dist(w[1])))
                .fold(f64::INFINITY, f64::min);
            let cmds = crate::formats::dst::stream_with(&d, &doc.settings.export_options());
            let file = cmds
                .windows(2)
                .filter(|w| {
                    w[0].op == crate::formats::Op::Stitch && w[1].op == crate::formats::Op::Stitch
                })
                .map(|w| P::new(w[0].x, w[0].y).dist(P::new(w[1].x, w[1].y)))
                .fold(f64::INFINITY, f64::min);
            (plan, file, d.stitch_count())
        };
        // The usual (0.3 mm) holds; the shortest there is (0.1 mm, as
        // ZigZag sewed before 0.1.21) lets these sources sew short ones.
        doc.settings.min_stitch_mm = 0.1;
        let (plan, file, usual) = shortest(&doc);
        assert!(plan < 3.0 && file < 3.0, "at 0.1 mm the plan has short stitches");
        for mm in [DEFAULT_MIN_STITCH_MM, 0.4, 0.6] {
            doc.settings.min_stitch_mm = mm;
            let (plan, file, n) = shortest(&doc);
            assert!(plan >= mm * 10.0 - 1e-6, "{mm}: {plan} in the plan");
            assert!(file >= mm * 10.0, "{mm}: {file} in the file");
            // Merged or sewn in another order, not thinned out.
            assert!(n as f64 > usual as f64 * 0.97, "{mm}: {n} of {usual}");
        }
    }

    #[test]
    fn the_object_map_says_which_object_every_command_is_for() {
        // Two squares in one thread (joined: the second begins where the
        // first ends, near enough to sew across) and a line in another.
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="30mm" viewBox="0 0 60 30">
            <rect id="left" x="5" y="5" width="12" height="12" fill="#203040"/>
            <rect id="right" x="17.5" y="5" width="12" height="12" fill="#203040"/>
            <path id="line" d="M35 5 L55 25" fill="none" stroke="#c00000" stroke-width="0.3"/>
        </svg>"##;
        let doc = Document::from_svg(svg, "t", None).unwrap();
        let d = doc.plan();
        for ext in ["dst", "exp", "pes", "jef", "vp3"] {
            let map = doc.object_map(&d, ext, &format!("t.{ext}")).unwrap();
            let ranges = map["ranges"].as_array().unwrap();
            // Every command once, in order, none left out.
            let mut next = 0;
            for r in ranges {
                assert_eq!(r["first"], next, "{ext}");
                next = r["last"].as_u64().unwrap() + 1;
            }
            // (The same stream the writers write.)
            if ext == "dst" {
                let cmds = crate::formats::dst::stream_with(&d, &doc.settings.export_options());
                assert_eq!(next as usize, cmds.len());
                let n = cmds
                    .iter()
                    .filter(|c| c.op == crate::formats::Op::Stitch)
                    .count() as u64;
                let last = ranges
                    .iter()
                    .filter_map(|r| r["last_stitch"].as_u64())
                    .max()
                    .unwrap();
                assert_eq!(last + 1, n);
            }
            // Left, right, a change of thread, the line, the end.
            let who: Vec<Option<u64>> = ranges.iter().map(|r| r["object"].as_u64()).collect();
            assert_eq!(who, [Some(0), Some(1), None, Some(2), None], "{ext}");
            // Each object by name, with its share of the stitches.
            let objects = map["objects"].as_array().unwrap();
            let names: Vec<&str> = objects
                .iter()
                .map(|o| o["name"].as_str().unwrap())
                .collect();
            assert_eq!(names, ["left", "right", "line"]);
            assert_eq!(objects[2]["kind"], "run");
            for (o, r) in objects.iter().zip([&ranges[0], &ranges[1], &ranges[3]]) {
                assert_eq!(
                    o["commands"],
                    r["last"].as_u64().unwrap() - r["first"].as_u64().unwrap() + 1
                );
                assert!(
                    o["stitches"].as_u64().unwrap()
                        >= d.per_shape[o["index"].as_u64().unwrap() as usize] as u64 - 2,
                    "{ext}: {} in the file of {} planned",
                    o["stitches"],
                    d.per_shape[o["index"].as_u64().unwrap() as usize]
                );
            }
            // The line's stitches begin (with the jump to them) after the
            // change of thread, where the squares ended; all on the cloth.
            for r in ranges {
                let (x, y) = (
                    r["at_mm"][0].as_f64().unwrap(),
                    r["at_mm"][1].as_f64().unwrap(),
                );
                assert!(x.abs() <= 30.0 && y.abs() <= 15.0, "{ext}: {r}");
            }
        }
        assert!(doc.object_map(&d, "pen", "t.pen").is_none());
        assert_eq!(
            Document::object_map_path(Path::new("/tmp/a b/logo.exp")),
            Path::new("/tmp/a b/logo.exp.objects.json")
        );
    }

    #[test]
    fn old_threadline_settings_attribute_still_reads_and_is_renamed() {
        let xml = r#"<svg xmlns="http://www.w3.org/2000/svg" width="10mm" height="10mm" viewBox="0 0 10 10" data-threadline="fabric=standard overlaps=1 hat=0 hoop=0"><circle id="dot" cx="5" cy="5" r="5" fill="red"/></svg>"#;
        let d = Document::from_svg(xml, "old", None).unwrap();
        assert!(
            d.settings.remove_overlaps,
            "settings read from data-threadline"
        );
        let out = d.to_svg().unwrap();
        assert!(
            out.contains("data-zigzag=\"fabric=standard overlaps=1"),
            "{out}"
        );
        assert!(!out.contains("data-threadline"), "{out}");
    }

    #[test]
    fn apply_edits_matches_reverse_replace_range_in_linear_time() {
        let src = "abcdefghij";
        assert_eq!(apply_edits(src, vec![]), src);
        // Unsorted edits, multiple insertions at the same offset, and an
        // insertion at the start of a replacement range.
        let edits = vec![
            (7..9, "XY".to_string()),
            (2..2, "[1]".to_string()),
            (2..2, "[2]".to_string()),
            (2..4, "CD".to_string()),
            (0..0, "^".to_string()),
            (10..10, "$".to_string()),
        ];
        assert_eq!(apply_edits(src, edits), "^ab[1][2]CDefgXYj$");
    }

    #[test]
    fn measure_root_transform_matches_full_svg_probe() {
        let full_probe = |xml: &str| -> [f64; 6] {
            let close = xml.rfind("</svg>").unwrap();
            let mut probe = xml.to_string();
            probe.insert_str(
                close,
                r#"<path id="tl-probe" d="M0 0 L1 0 L0 1 Z" fill="black"/>"#,
            );
            let tree = svg::parse_tree(probe.as_bytes()).unwrap();
            let t = tree.node_by_id("tl-probe").unwrap().abs_transform();
            [
                t.sx as f64,
                t.ky as f64,
                t.kx as f64,
                t.sy as f64,
                t.tx as f64,
                t.ty as f64,
            ]
        };
        for svg in [
            EMPTY_SVG,
            ILLUSTRATOR,
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="80mm" height="40mm" viewBox="10 20 160 80"><rect x="10" y="20" width="20" height="20" fill="#000"/></svg>"##,
        ] {
            let d = Document::from_svg(svg, "t", None).unwrap();
            assert_eq!(
                Document::measure_root_transform(&d.xml).unwrap(),
                full_probe(&d.xml)
            );
        }
    }
}

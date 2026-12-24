//! SVG import: flattens an SVG (via usvg) into fill and stroke shapes in
//! embroidery units (0.1 mm), carrying colors and stitch parameters.

use crate::geom::{FillRule, P, Polyline, flatten_cubic, flatten_quad};
use crate::params::{Kind, Params};
use anyhow::{Context, Result};
use usvg::tiny_skia_path::PathSegment;

pub(crate) mod inkstitch;

/// usvg works in CSS px (96 per inch); embroidery units are 0.1 mm.
pub const PX_TO_UNITS: f64 = 254.0 / 96.0;

/// Curve flattening tolerance in embroidery units (0.03 mm).
const FLATTEN_TOL: f64 = 0.3;

#[derive(Clone, Debug)]
pub enum Geometry {
    /// Closed rings of a filled area.
    Fill {
        rings: Vec<Polyline>,
        rule: FillRule,
    },
    /// Center lines of a stroke; `width` in units.
    Stroke {
        lines: Vec<(Polyline, bool)>,
        width: f64,
    },
}

impl Geometry {
    /// Vertices of all rings or stroke centerlines, in design units.
    pub fn points(&self) -> impl Iterator<Item = &P> {
        let (rings, lines): (&[Polyline], &[(Polyline, bool)]) = match self {
            Self::Fill { rings, .. } => (rings, &[]),
            Self::Stroke { lines, .. } => (&[], lines),
        };
        rings.iter().chain(lines.iter().map(|(line, _)| line)).flatten()
    }
}

/// Which paint of an SVG element a shape came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    Fill,
    Stroke,
}

#[derive(Clone, Debug)]
pub struct Shape {
    /// Source element id (the key used to save settings back into the SVG).
    pub id: String,
    pub part: Part,
    /// Nearest named element (the element's own id, else its layer/group id).
    pub label: String,
    /// Thread color (the SVG paint unless overridden with `t=`).
    pub color: [u8; 3],
    /// The paint color in the SVG.
    pub paint: [u8; 3],
    pub geometry: Geometry,
    pub params: Params,
    /// Stable identity within an editing session.
    pub uid: usize,
    /// Ids of the groups this element sits in, outermost first (ZigZag's
    /// own wrapper groups left out).
    pub groups: Vec<String>,
    /// Where it's in a layer (which isn't one of its `groups`) that says
    /// how what's in it is sewn: every group it's in, the layers too.
    /// Otherwise empty.
    pub layered: Vec<String>,
    /// The stroke of an element that's also filled: the outline of that
    /// shape. Each of its subpaths is an edge to sew along (two of them
    /// are never the two rails of one satin column, as a stroked path's
    /// alone can be).
    pub outline: bool,
    /// Where the element's own origin is (units, as the geometry): the
    /// artwork's, for an element nothing has moved. What repeats across
    /// the canvas inside a shape, a fill's rows and the needle points
    /// along them, is laid out from here: shapes drawn together line up
    /// with each other, and a shape that's moved or turned takes its
    /// stitches with it, as they were, instead of sliding under a grid
    /// that stays put (which changes how its parts are sewn, and joined,
    /// with every move; as would opening the file again, were the grid
    /// laid out from the middle of the design, wherever that is by then).
    pub origin: P,
    /// Satin columns sewn as one satin (see `design::joined_satin`): how
    /// many of the geometry's subpaths are each column's, one after
    /// another. Only the planner makes these; empty for every element read.
    pub joined: Vec<usize>,
    /// Outline-based satin, distinct from automatic and explicit two-rail satin.
    pub satin_guides: Option<crate::stitch::satin_guides::SatinGuides>,
    /// Its stitches as edited by hand, sewn instead of the ones its
    /// outline and settings would be given (see [`crate::edited`]).
    pub stitches: Option<std::sync::Arc<crate::edited::Stitches>>,
    /// A photo's picture (see [`crate::params::Kind::Photo`]): the image
    /// the document keeps for this frame, as it's written in the file.
    /// Only a document gives a shape one (see
    /// [`crate::document::Document::add_photo`]).
    pub photo: Option<crate::document::references::ReferenceSource>,
}

impl Shape {
    /// Every thread it's sewn in, once each (see [`crate::params::Params::threads`]).
    pub fn threads(&self) -> Vec<[u8; 3]> {
        self.params.threads(self.color)
    }

    /// Change every thread it has, each to what `to` gives for it. Whether
    /// any did.
    pub fn map_threads(&mut self, mut to: impl FnMut([u8; 3]) -> [u8; 3]) -> bool {
        let mut changed = false;
        let mut to = |c| {
            let now = to(c);
            changed |= now != c;
            now
        };
        // (A tartan with no sett of its own makes one from its thread: its
        // stripes are threads too, and it gets one of its own where the
        // new thread wouldn't make the same.)
        let made = (self.params.kind == Some(Kind::Tartan) && self.params.sett.is_none())
            .then(|| self.params.tartan_sett(self.color));
        self.color = to(self.color);
        self.params.map_threads(&mut to);
        if let Some(mut sett) = made {
            sett.iter_mut().for_each(|s| s.0 = to(s.0));
            if sett != self.params.tartan_sett(self.color) {
                self.params.sett = Some(sett);
            }
        }
        changed
    }

    /// [`Shape::map_threads`] by (thread, new thread) pairs, all at once:
    /// two can change places.
    pub fn swap_threads(&mut self, swaps: &[([u8; 3], [u8; 3])]) -> bool {
        self.map_threads(|c| swaps.iter().find(|s| s.0 == c).map_or(c, |s| s.1))
    }
}

impl Shape {
    /// Whether satin guides belong on it: a satin's area, or one whose
    /// stitches are switched off for now. Any other stitch type has no use
    /// for them, however it was chosen, and [`crate::document::Document::sync`]
    /// takes them off.
    pub fn keeps_satin_guides(&self) -> bool {
        self.part == Part::Fill
            && matches!(self.params.kind, Some(crate::params::Kind::Satin | crate::params::Kind::Skip))
            && !self.params.is_border()
    }

    /// The satin guides it's sewn by, if it has any that count.
    pub fn guides(&self) -> Option<&crate::stitch::satin_guides::SatinGuides> {
        self.satin_guides.as_ref().filter(|_| self.keeps_satin_guides())
    }

    /// Whether it's an area whose stitches are given (lettering in a BX
    /// font, or edited by hand) and not made from its outline. What it
    /// covers is that outline, whatever its type: no satin columns are
    /// looked for in it, which none of its stitches would be sewn by. (In
    /// a BX letter, traced from its stitches, that's slow work.) Not a
    /// border, sewn along the outline: that doesn't cover what's inside.
    pub fn is_stitched_area(&self) -> bool {
        self.stitches.is_some() && matches!(self.geometry, Geometry::Fill { .. }) && !self.params.is_border()
    }

    /// Lettering in a single-line font (see `retraced`): lines that are a
    /// fill's. Each line is a stroke of a letter, sewn along itself; never
    /// two of them the rails of one column.
    pub fn is_single_line(&self) -> bool {
        self.part == Part::Fill && matches!(self.geometry, Geometry::Stroke { .. })
    }

    /// Whether subpaths can form a satin column. Explicit rail selection
    /// takes precedence over a detached outline's independent centerlines.
    pub fn can_pair_rails(&self) -> bool {
        !self.outline && !self.is_single_line()
            && (self.params.centerlines != Some(true) || self.params.satin_rails().is_some())
    }

    /// The groups that give it settings, outermost first: those it's in,
    /// and a layer that says how what's in it is sewn.
    pub(crate) fn given_by(&self) -> &[String] {
        if self.layered.is_empty() { &self.groups } else { &self.layered }
    }

    /// Only keep an explicit off setting when a group would turn it on.
    pub fn trim_before_setting(&self, on: bool) -> Option<bool> {
        if on {
            return Some(true);
        }
        let base = || {
            self.given_by()
                .iter()
                .rev()
                .find_map(|id| Params::parse(id).trim_before)
        };
        let inherited = if self.part == Part::Stroke {
            self.inherited_stroke_trim_before().or_else(base)
        } else {
            base()
        };
        (inherited == Some(true)).then_some(false)
    }

    /// A stroke-specific group setting takes precedence over plain tokens.
    pub(crate) fn inherited_stroke_trim_before(&self) -> Option<bool> {
        self.given_by()
            .iter()
            .rev()
            .find_map(|id| stroke_only(id).trim_before)
    }
}

/// ZigZag's own wrapper groups (placed artwork, pastes, lettering, pen
/// drawings) aren't groups the user made.
pub fn is_wrapper_group(id: &str) -> bool {
    ["tl-added-", "tl-paste-", "tl-lettering-", "tl-drawing-"]
        .iter()
        .any(|p| id.starts_with(p))
}

/// Ids of groups that are layers rather than groups someone made: Inkscape
/// layers anywhere, and at the top of the document Illustrator's default
/// "Layer 1" layers and clipped frames (Figma). Clicking selects inside a
/// layer, the way Illustrator does; any other group selects as a whole, even
/// one that holds the entire design.
pub fn layer_ids(data: &[u8]) -> std::collections::HashSet<String> {
    let Ok(text) = std::str::from_utf8(data) else {
        return std::collections::HashSet::new();
    };
    let Ok(doc) = parse_xml(text) else {
        return std::collections::HashSet::new();
    };
    layer_ids_in(&doc)
}

/// [`layer_ids`] of an already parsed document.
fn layer_ids_in(doc: &roxmltree::Document) -> std::collections::HashSet<String> {
    let mut out = std::collections::HashSet::new();
    let layer_name = |s: &str| {
        let l = s.to_ascii_lowercase();
        let Some(rest) = l.strip_prefix("layer") else {
            return false;
        };
        let rest = rest.trim_start_matches(['_', ' ', '-']);
        !rest.is_empty()
            && rest.starts_with(|c: char| c.is_ascii_digit())
            && rest
                .chars()
                .all(|c| c.is_ascii_digit() || c == '-' || c == '_')
    };
    for n in doc
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "g")
    {
        let Some(id) = n.attribute("id") else {
            continue;
        };
        let inkscape = n
            .attributes()
            .any(|a| a.name() == "groupmode" && a.value() == "layer");
        let top = n.ancestors().skip(1).filter(|a| a.is_element()).all(|a| {
            a.tag_name().name() == "svg" || a.attribute("id").is_some_and(is_wrapper_group)
        });
        // A group named in ZigZag can itself be called "Layer 1".
        let named = !n.has_attribute(crate::document::GROUP_NAME_ATTR)
            && (layer_name(id) || n.attribute("data-name").is_some_and(layer_name));
        let clipped = n.attribute("clip-path").is_some()
            || n.attribute("style")
                .is_some_and(|s| s.contains("clip-path"));
        if inkscape || (top && (named || clipped)) {
            out.insert(id.to_string());
        }
    }
    out
}

pub fn load_file(path: &std::path::Path) -> Result<Vec<Shape>> {
    let data = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    load(&data)
}

/// The fonts lettering can use: the system's, and any added since
/// ([`add_fonts`]).
pub fn fontdb() -> std::sync::Arc<usvg::fontdb::Database> {
    let db = fonts_cell()
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    if let Some(db) = db {
        return db;
    }
    let mut w = fonts_cell().write().unwrap_or_else(|e| e.into_inner());
    // (Another thread may have loaded them while this one waited.)
    w.get_or_insert_with(|| {
        // Loading system fonts is slow; do it once per process.
        let mut db = usvg::fontdb::Database::new();
        db.load_system_fonts();
        // (And the ones that come with ZigZag, and the app's own named
        // before there was a database.)
        let bundled = bundled_font_dir().map(|d| font_files(&d)).unwrap_or_default();
        for f in bundled.into_iter().chain(std::mem::take(&mut *waiting_fonts())) {
            let _ = db.load_font_file(f);
        }
        set_stand_ins(&mut db);
        std::sync::Arc::new(db)
    })
    .clone()
}

/// Have `serif` and `sans-serif` name fonts that are here. Text in a font
/// that isn't is drawn in the serif one, and not at all without it: a Linux
/// computer can have neither Times New Roman nor the one its settings name.
fn set_stand_ins(db: &mut usvg::fontdb::Database) {
    use usvg::fontdb::{Database, Family, Query};
    const SERIF: [&str; 6] =
        ["Times New Roman", "Liberation Serif", "Noto Serif", "DejaVu Serif", "FreeSerif", "Nimbus Roman"];
    const SANS: [&str; 6] = ["Arial", "Liberation Sans", "Noto Sans", "DejaVu Sans", "FreeSans", "Nimbus Sans"];
    // (Comes with ZigZag.)
    const OURS: [&str; 1] = ["Oswald"];
    let here = |db: &Database, f: Family| db.query(&Query { families: &[f], ..Default::default() }).is_some();
    let first = |db: &Database, names: &[&'static str]| names.iter().copied().find(|n| here(db, Family::Name(n)));
    if !here(db, Family::Serif)
        && let Some(f) = first(db, &[&SERIF[..], &SANS, &OURS].concat())
    {
        db.set_serif_family(f);
    }
    if !here(db, Family::SansSerif)
        && let Some(f) = first(db, &[&SANS[..], &SERIF, &OURS].concat())
    {
        db.set_sans_serif_family(f);
    }
}

/// The fonts that come with ZigZag: a `fonts` folder (with its list,
/// `fonts.json`) in the Mac app's Resources, or beside the program
/// elsewhere; in a debug build, the source tree's. `ZIGZAG_FONT_DIR` names
/// another folder of font files instead (the letter census uses it to try
/// fonts that aren't installed).
pub fn bundled_font_dir() -> Option<std::path::PathBuf> {
    if let Some(d) = std::env::var_os("ZIGZAG_FONT_DIR") {
        return Some(d.into());
    }
    let exe = std::env::current_exe().ok()?;
    let by_exe = exe.parent()?;
    #[allow(unused_mut)]
    let mut places = vec![by_exe.join("../Resources/fonts"), by_exe.join("fonts")];
    // (Not in a release build: that would name the folder it was built in.)
    #[cfg(debug_assertions)]
    places.push(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fonts"));
    places.into_iter().find(|p| p.join("fonts.json").is_file())
}

/// Every font file (TTF, OTF, TTC) in `dir` and the folders in it, sorted.
pub fn font_files(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    files_in(dir, &|p| {
        p.extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "ttf" | "otf" | "ttc"))
    })
}

/// The files `wanted` in `dir` and the folders in it, sorted.
pub fn files_in(dir: &std::path::Path, wanted: &dyn Fn(&std::path::Path) -> bool) -> Vec<std::path::PathBuf> {
    fn walk(
        dir: &std::path::Path,
        depth: usize,
        wanted: &dyn Fn(&std::path::Path) -> bool,
        out: &mut Vec<std::path::PathBuf>,
    ) {
        if depth > 16 {
            return;
        }
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        let mut entries: Vec<std::path::PathBuf> = rd.flatten().map(|e| e.path()).collect();
        entries.sort();
        for p in entries {
            if p.is_dir() {
                // (A linked file is read; a linked folder isn't followed,
                // as it can lead back up the tree.)
                if !p.is_symlink() {
                    walk(&p, depth + 1, wanted, out);
                }
            } else if wanted(&p) {
                out.push(p);
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, 0, wanted, &mut out);
    out
}

fn waiting_fonts() -> std::sync::MutexGuard<'static, Vec<std::path::PathBuf>> {
    static FILES: std::sync::Mutex<Vec<std::path::PathBuf>> = std::sync::Mutex::new(Vec::new());
    FILES.lock().unwrap_or_else(|e| e.into_inner())
}

/// Font files lettering should always have: the fonts an app ships with,
/// or keeps from earlier downloads. Named at launch, before anything is
/// parsed, and cheap: if the system's fonts haven't been read yet, these
/// are read along with them (so nothing parsed can miss them); if they
/// have, they're added now ([`add_fonts`]).
pub fn use_fonts(files: Vec<std::path::PathBuf>) {
    {
        let cell = fonts_cell().write().unwrap_or_else(|e| e.into_inner());
        if cell.is_none() {
            waiting_fonts().extend(files);
            return;
        }
    }
    add_fonts(&files);
}

/// How many font faces lettering can use: it changes when fonts are added
/// (BX fonts too, see [`crate::formats::bx`]), so what was measured in a
/// font that wasn't there yet can be measured again.
pub fn font_faces() -> usize {
    fontdb().len() + crate::formats::bx::generation()
}

/// What kind of letters a font has, as CSS's generic families sort them:
/// for a computer without the font to set its text in one like it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FontLike {
    Serif,
    Sans,
    Script,
    Mono,
}

impl FontLike {
    pub const ALL: [FontLike; 4] = [FontLike::Serif, FontLike::Sans, FontLike::Script, FontLike::Mono];

    pub fn name(self) -> &'static str {
        match self {
            FontLike::Serif => "serif",
            FontLike::Sans => "sans",
            FontLike::Script => "script",
            FontLike::Mono => "mono",
        }
    }

    pub fn parse(s: &str) -> Option<FontLike> {
        FontLike::ALL.into_iter().find(|l| l.name() == s)
    }

    /// The fonts to fall back on, after the one named, as `font-family`
    /// lists them: a script font that comes with ZigZag (so a script stays
    /// a script everywhere), else the system's own of that kind.
    pub fn fallbacks(self) -> &'static str {
        match self {
            FontLike::Serif => "serif",
            FontLike::Sans => "sans-serif",
            FontLike::Script => "'Dancing Script', cursive",
            FontLike::Mono => "monospace",
        }
    }

    /// What kind of letters a font face has: as it says of itself (see
    /// [`Self::said`]), else as its letters measure ([`Self::measured`]).
    pub fn of_face(face: &ttf_parser::Face) -> Option<FontLike> {
        Self::said(face).or_else(|| Self::measured(face))
    }

    /// As a font describes itself: monospaced, or else its OS/2 table's
    /// family class (IBM's: serifs, sans, scripts) or, where that's left
    /// unsaid, its PANOSE numbers. None where it says neither, or calls
    /// itself decorative or symbols.
    fn said(face: &ttf_parser::Face) -> Option<FontLike> {
        if face.is_monospaced() {
            return Some(FontLike::Mono);
        }
        let os2 = face.raw_face().table(ttf_parser::Tag::from_bytes(b"OS/2"))?;
        // sFamilyClass's high byte (offset 30), then PANOSE's family kind
        // and serif style (offsets 32 and 33).
        let class = *os2.get(30)?;
        let (kind, serifs) = (*os2.get(32)?, *os2.get(33)?);
        match class {
            1..=5 | 7 => return Some(FontLike::Serif),
            8 => return Some(FontLike::Sans),
            10 => return Some(FontLike::Script),
            _ => {}
        }
        match (kind, serifs) {
            (3, _) => Some(FontLike::Script),
            (2, 11..=13) => Some(FontLike::Sans),
            (2, 2..=10 | 14) => Some(FontLike::Serif),
            _ => None,
        }
    }

    /// As its capital I measures: leaning (a script's, upright as the
    /// face is meant to be), or wider at its foot than half way up (serifs),
    /// or neither (sans). None without an I.
    fn measured(face: &ttf_parser::Face) -> Option<FontLike> {
        let glyph = face.glyph_index('I')?;
        let mut outline = Flatten::default();
        let bounds = face.outline_glyph(glyph, &mut outline)?;
        outline.close();
        let (bottom, h) = (bounds.y_min as f32, (bounds.y_max - bounds.y_min) as f32);
        if h <= 0.0 {
            return None;
        }
        let at = |t: f32| outline.across(bottom + t * h);
        let (low, high) = (at(0.25)?, at(0.75)?);
        // Lean: how far the stroke's middle moves across for its height,
        // past what an italic leans (its own angle, else a usual 11°): an
        // italic sans isn't a script.
        let slant = if face.is_italic() || face.is_oblique() {
            match face.italic_angle() {
                a if a != 0.0 => (-a).to_radians().tan(),
                _ => 0.2,
            }
        } else {
            0.0
        };
        let lean = ((high.0 + high.1) - (low.0 + low.1)) / 2.0 / (0.5 * h) - slant;
        if lean.abs() > 0.15 {
            return Some(FontLike::Script);
        }
        let middle = at(0.5)?;
        let width = |s: (f32, f32)| s.1 - s.0;
        // More than one stroke half way up, leaning a little: a swash or
        // a loop (a script's capitals), where a plain I has one. (Upright,
        // it's more likely an outline or inline face.)
        if outline.crossings(bottom + 0.5 * h) > 2 && lean.abs() > 0.05 {
            return Some(FontLike::Script);
        }
        // Its foot, however thin the serifs (hairlines, as Didot's).
        let foot = [0.005, 0.01, 0.02, 0.035]
            .into_iter()
            .filter_map(at)
            .map(width)
            .fold(0.0, f32::max);
        Some(if foot > 1.5 * width(middle) {
            FontLike::Serif
        } else {
            FontLike::Sans
        })
    }
}

/// A glyph's outline as straight lines, to measure across.
#[derive(Default)]
struct Flatten {
    lines: Vec<((f32, f32), (f32, f32))>,
    at: (f32, f32),
    start: (f32, f32),
}

impl Flatten {
    fn close(&mut self) {
        if self.at != self.start {
            self.lines.push((self.at, self.start));
        }
        self.at = self.start;
    }

    /// How many times the outline crosses height `y`.
    fn crossings(&self, y: f32) -> usize {
        self.lines
            .iter()
            .filter(|&&((_, y0), (_, y1))| (y0 <= y) != (y1 <= y))
            .count()
    }

    /// The leftmost and rightmost of the outline at height `y`.
    fn across(&self, y: f32) -> Option<(f32, f32)> {
        let mut xs = self.lines.iter().filter_map(|&((x0, y0), (x1, y1))| {
            ((y0 <= y) != (y1 <= y)).then(|| x0 + (y - y0) / (y1 - y0) * (x1 - x0))
        });
        let first = xs.next()?;
        Some(xs.fold((first, first), |(a, b), x| (a.min(x), b.max(x))))
    }
}

impl ttf_parser::OutlineBuilder for Flatten {
    fn move_to(&mut self, x: f32, y: f32) {
        self.close();
        self.at = (x, y);
        self.start = (x, y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.lines.push((self.at, (x, y)));
        self.at = (x, y);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let p0 = self.at;
        for i in 1..=8 {
            let t = i as f32 / 8.0;
            let u = 1.0 - t;
            self.line_to(
                u * u * p0.0 + 2.0 * u * t * x1 + t * t * x,
                u * u * p0.1 + 2.0 * u * t * y1 + t * t * y,
            );
        }
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let p0 = self.at;
        for i in 1..=8 {
            let t = i as f32 / 8.0;
            let u = 1.0 - t;
            let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
            self.line_to(
                a * p0.0 + b * x1 + c * x2 + d * x,
                a * p0.1 + b * y1 + c * y2 + d * y,
            );
        }
    }
    fn close(&mut self) {
        Flatten::close(self);
    }
}

/// What kind of letters font `family` has (see [`FontLike::of_face`]),
/// if it's here and says.
pub fn font_like(family: &str) -> Option<FontLike> {
    type Known = std::collections::HashMap<(String, usize), Option<FontLike>>;
    static KNOWN: std::sync::Mutex<Option<Known>> = std::sync::Mutex::new(None);
    let key = (family.to_lowercase(), font_faces());
    if let Some(v) = KNOWN.lock().unwrap().get_or_insert_with(Default::default).get(&key) {
        return *v;
    }
    let db = fontdb();
    let query = usvg::fontdb::Query {
        families: &[usvg::fontdb::Family::Name(family)],
        ..Default::default()
    };
    let like = db.query(&query).and_then(|id| {
        // (Only the family itself: not one fontdb would put in its place.)
        let named = db
            .face(id)?
            .families
            .iter()
            .any(|(n, _)| n.eq_ignore_ascii_case(family));
        if !named {
            return None;
        }
        db.with_face_data(id, |data, idx| {
            ttf_parser::Face::parse(data, idx).ok().and_then(|f| FontLike::of_face(&f))
        })
        .flatten()
    });
    KNOWN
        .lock()
        .unwrap()
        .get_or_insert_with(Default::default)
        .insert(key, like);
    like
}

/// Characters that are never drawn anyway: joiners, soft hyphens, variation selectors.
fn is_unseen(c: char) -> bool {
    matches!(c, '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{2060}' | '\u{fe00}'..='\u{fe0f}')
}

/// The characters of `text` that font `family` has no glyph for, each
/// once, in order (none if the family itself isn't there: that's another
/// matter). Such a character is drawn as the font's missing-character box
/// (see `parse_tree`).
pub fn font_lacks(family: &str, text: &str) -> Vec<char> {
    let mut wanted: Vec<char> = Vec::new();
    for c in text.chars() {
        if !c.is_whitespace() && !c.is_control() && !is_unseen(c) && !wanted.contains(&c) {
            wanted.push(c);
        }
    }
    if wanted.is_empty() {
        return Vec::new();
    }
    // (A BX font's letters are its keys': see `formats::bx`.)
    if let Some(bx) = crate::formats::bx::font_of_family(family) {
        return wanted.into_iter().filter(|&c| !bx.has(c)).collect();
    }
    type Cache =
        std::collections::HashMap<(usize, String), Option<std::collections::HashMap<char, bool>>>;
    static CACHE: std::sync::Mutex<Option<Cache>> = std::sync::Mutex::new(None);
    let db = fontdb();
    let key = (db.len(), family.to_string());
    let mut missing: Vec<char> = Vec::new();
    {
        let mut guard = CACHE.lock().unwrap_or_else(|e| e.into_inner());
        let cache = guard.get_or_insert_with(Default::default);
        match cache.get(&key) {
            Some(None) => return Vec::new(),
            Some(Some(chars)) => {
                let mut out = Vec::new();
                for &c in &wanted {
                    match chars.get(&c) {
                        Some(&lacks) => {
                            if lacks {
                                out.push(c);
                            }
                        }
                        None => missing.push(c),
                    }
                }
                if missing.is_empty() {
                    return out;
                }
            }
            None => missing = wanted.clone(),
        }
    }
    let query = usvg::fontdb::Query {
        families: &[usvg::fontdb::Family::Name(family)],
        ..Default::default()
    };
    let resolved: Option<Vec<(char, bool)>> = db.query(&query).and_then(|id| {
        db.with_face_data(id, |data, idx| {
            let face = ttf_parser::Face::parse(data, idx).ok()?;
            Some(
                missing
                    .iter()
                    .map(|&c| (c, face.glyph_index(c).is_none()))
                    .collect(),
            )
        })
        .flatten()
    });
    let mut guard = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let cache = guard.get_or_insert_with(Default::default);
    if cache.len() > 256 {
        cache.clear();
    }
    match resolved {
        None => {
            cache.insert(key, None);
            Vec::new()
        }
        Some(results) => {
            let entry = cache
                .entry(key)
                .or_insert_with(|| Some(std::collections::HashMap::new()));
            let map = entry.get_or_insert_with(Default::default);
            for (c, lacks) in results {
                map.insert(c, lacks);
            }
            wanted
                .into_iter()
                .filter(|c| map.get(c).copied().unwrap_or(false))
                .collect()
        }
    }
}

fn fonts_cell() -> &'static std::sync::RwLock<Option<std::sync::Arc<usvg::fontdb::Database>>> {
    static DB: std::sync::RwLock<Option<std::sync::Arc<usvg::fontdb::Database>>> =
        std::sync::RwLock::new(None);
    &DB
}

/// Make font files usable for lettering from now on: fonts downloaded from
/// ZigZag's catalogue into the app's own folder, say. Designs parsed before
/// keep the fonts they were parsed with; anything parsed after sees these.
/// Returns how many faces were added (a file can hold several).
pub fn add_fonts(files: &[std::path::PathBuf]) -> usize {
    // Read before the list of fonts is locked: hundreds of files take a
    // while, and the window looks at its fonts every frame.
    let mut new = usvg::fontdb::Database::new();
    for f in files {
        // A file that isn't a font adds nothing (fontdb logs it).
        let _ = new.load_font_file(f);
    }
    // (The system's, loaded first if they weren't yet.)
    fontdb();
    if new.is_empty() {
        return 0;
    }
    // Held from looking at the fonts there are to putting the longer list
    // back, so two calls at once don't each drop the other's.
    let mut cell = fonts_cell().write().unwrap_or_else(|e| e.into_inner());
    let mut db = cell.as_deref().cloned().unwrap_or_default();
    for face in new.faces() {
        db.push_face_info(face.clone());
    }
    *cell = Some(std::sync::Arc::new(db));
    new.len()
}

/// Make a font usable for lettering from its bytes: the web build, which
/// has no font files to name (see [`add_fonts`]). Returns how many faces
/// were added.
pub fn add_font_data(data: Vec<u8>) -> usize {
    fontdb();
    let mut cell = fonts_cell().write().unwrap_or_else(|e| e.into_inner());
    let mut db = cell.as_deref().cloned().unwrap_or_default();
    let before = db.len();
    db.load_font_data(data);
    let added = db.len() - before;
    if added > 0 {
        *cell = Some(std::sync::Arc::new(db));
    }
    added
}

/// The font database for parsing one SVG: the system fonts only when it
/// could hold text. Scanning them takes 100 ms or more (far longer than
/// reading and planning a typical design), and nothing else uses fonts.
fn fontdb_if(may_have_text: bool) -> std::sync::Arc<usvg::fontdb::Database> {
    if may_have_text {
        return fontdb();
    }
    static EMPTY: std::sync::OnceLock<std::sync::Arc<usvg::fontdb::Database>> =
        std::sync::OnceLock::new();
    EMPTY
        .get_or_init(|| std::sync::Arc::new(usvg::fontdb::Database::new()))
        .clone()
}

/// Whether raw SVG bytes could hold text (or an image, which may be an SVG
/// with text of its own). Errs towards yes: compressed data always could.
fn bytes_may_have_text(data: &[u8]) -> bool {
    let has = |word: &[u8]| data.windows(word.len()).any(|w| w == word);
    data.starts_with(&[0x1f, 0x8b])
        || has(b"<text")
        || has(b":text")
        || has(b"<image")
        || has(b":image")
}

// Decompress before stripping images, so SVGZ cannot bypass the no-decode
// boundary. The resolver below also denies all external file access.
fn image_free_xml(data: &[u8]) -> Result<std::borrow::Cow<'_, [u8]>> {
    use std::borrow::Cow;
    let unpacked;
    let xml = if data.starts_with(&[0x1f, 0x8b]) {
        unpacked = usvg::decompress_svgz(data).context("decompressing SVG")?;
        &unpacked[..]
    } else {
        data
    };
    // Avoid another XML parse/allocation for the ordinary embroidery path.
    // Preserve the original compressed input when no image can be present.
    if ![b"image".as_slice(), b"feImage".as_slice()]
        .iter()
        .any(|word| xml.windows(word.len()).any(|w| w == *word))
    {
        return Ok(Cow::Borrowed(data));
    }
    let clean = crate::document::references::reference_free_svg(
        std::str::from_utf8(xml).context("SVG must be UTF-8 XML")?,
    )?;
    Ok(Cow::Owned(clean.into_bytes()))
}

pub fn parse_tree(data: &[u8]) -> Result<usvg::Tree> {
    let clean = image_free_xml(data)?;
    let data = clean.as_ref();
    let may_have_text = bytes_may_have_text(data);
    let doc = may_have_text
        .then(|| std::str::from_utf8(data).ok())
        .flatten()
        .and_then(|t| parse_xml(t).ok());
    let opt = text_options(doc.as_ref(), may_have_text);
    match &doc {
        Some(doc) => tree_of(doc, &opt),
        None => usvg::Tree::from_data(data, &opt).context("parsing SVG"),
    }
}

/// The usvg tree of a parsed SVG, with text that is one straight line.
///
/// usvg leaves out a text whose outline has no width or no height, as an
/// area with nothing in it. In a single-line font that's a letter: "I"
/// and "-" are one stroke, there and back. Such a text is read again with
/// a hairline stroke, which gives it a size. Only the tree has it: the
/// document doesn't (see [`HAIRLINE`]), and [`import_text`] reads the
/// fill alone.
fn tree_of(doc: &roxmltree::Document, opt: &usvg::Options) -> Result<usvg::Tree> {
    let tree = usvg::Tree::from_xmltree(doc, opt).context("parsing SVG")?;
    if !opt.fontdb.is_empty()
        && let Some(xml) = with_flat_text_stroked(doc, &tree)
        && let Ok(doc) = parse_xml(&xml)
        && let Ok(again) = usvg::Tree::from_xmltree(&doc, opt)
    {
        return Ok(again);
    }
    Ok(tree)
}

/// Only the bounding box needs a stroke. Keep it transparent so even a
/// real black stroke of the same width on another letter is distinct.
const HAIRLINE: &str = "stroke:#000;stroke-width:0.0123;stroke-opacity:0";

/// Resolve CSS, uses, units and transforms for placement. usvg writes the
/// temporary stroke on text spans. A path of the same width is artwork.
pub(crate) fn normalized_for_placement(tree: &usvg::Tree) -> Result<String> {
    let xml = tree.to_string(&usvg::WriteOptions {
        preserve_text: true,
        ..Default::default()
    });
    if !xml.contains(r#"stroke-opacity="0""#) || !xml.contains("<tspan") {
        return Ok(xml);
    }
    let doc = parse_xml(&xml)?;
    let mut edits = Vec::new();
    for span in doc.descendants().filter(|n| n.has_tag_name("tspan")) {
        if span.attribute("stroke") == Some("#000000")
            && span.attribute("stroke-width") == Some("0.0123")
            && span.attribute("stroke-opacity") == Some("0")
        {
            for a in span.attributes() {
                if matches!(a.name(), "stroke" | "stroke-width" | "stroke-opacity") {
                    // Include the space usvg writes before the attribute.
                    edits.push((a.range().start - 1..a.range().end, String::new()));
                }
            }
        }
    }
    Ok(crate::document::apply_edits(&xml, edits))
}

/// The SVG with a hairline stroke on each text that's missing from `tree`
/// because it's one straight line. None where there's no such text.
fn with_flat_text_stroked(doc: &roxmltree::Document, tree: &usvg::Tree) -> Option<String> {
    fn texts<'a>(g: &'a usvg::Group, out: &mut std::collections::HashSet<&'a str>) {
        for node in g.children() {
            match node {
                usvg::Node::Group(g) => texts(g, out),
                usvg::Node::Text(t) => {
                    out.insert(t.id());
                }
                _ => {}
            }
        }
    }
    let mut elements = doc
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "text")
        .peekable();
    elements.peek()?;
    let mut read = std::collections::HashSet::new();
    texts(tree.root(), &mut read);
    let source = doc.input_text();
    let mut xml = String::new();
    let mut done = 0;
    for n in elements {
        // (One with no id can't be told to be missing, but with a stroke
        // of its own it has a size, and isn't.)
        let there = match n.attribute("id") {
            Some(id) => read.contains(id),
            None => n.descendants().any(|n| {
                n.attribute("stroke").is_some_and(|v| v != "none")
                    || n.attribute("style").is_some_and(|v| v.contains("stroke:"))
            }),
        };
        if there || !draws_flat(n) {
            continue;
        }
        // (In the style, at its end: that wins over a `stroke` attribute.)
        let style = n.attributes().find(|a| a.name() == "style" && a.namespace().is_none());
        let (at, add) = match style {
            Some(a) => (a.range_value().end, format!(";{HAIRLINE}")),
            None => {
                let start = n.range().start;
                let name = source[start..].find(|c: char| c.is_whitespace() || c == '>' || c == '/')?;
                (start + name, format!(r#" style="{HAIRLINE}""#))
            }
        };
        xml.push_str(&source[done..at]);
        xml.push_str(&add);
        done = at;
    }
    if done == 0 {
        return None;
    }
    xml.push_str(&source[done..]);
    Some(xml)
}

/// Whether a `text` element has letters, and each of them is a straight
/// line across or down in the font it names: no width, or no height.
fn draws_flat(text: roxmltree::Node) -> bool {
    let mut any = false;
    let db = fontdb();
    for (font, letters) in named_fonts_in(text) {
        let query = usvg::fontdb::Query {
            families: &[usvg::fontdb::Family::Name(&font)],
            ..Default::default()
        };
        let flat = db.query(&query).and_then(|id| {
            db.with_face_data(id, |data, idx| {
                let face = ttf_parser::Face::parse(data, idx).ok()?;
                let mut boxes = letters.chars().filter_map(|c| {
                    face.glyph_bounding_box(face.glyph_index(c)?)
                });
                let first = boxes.next();
                any |= first.is_some();
                Some(first.into_iter().chain(boxes).all(|b| b.x_min == b.x_max || b.y_min == b.y_max))
            })
        });
        if flat.flatten() != Some(true) {
            return false;
        }
    }
    any
}

/// How an SVG's text is read: with the fonts there are (if it may have
/// any text), and a character the text's font hasn't got left as the
/// font's own missing-character box, the letters round it staying in the
/// font. (Left to itself, usvg sets the whole text in another font that
/// has the character: one curly apostrophe, and a single-line font's
/// letters come back as some other font's outlines.) Text its font has
/// none of, Japanese in a Latin font say, is still set in one that does.
/// `doc`: the SVG, where it could be read here.
fn text_options(doc: Option<&roxmltree::Document>, may_have_text: bool) -> usvg::Options<'static> {
    let mut opt = usvg::Options {
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_data: Box::new(|_, _, _| None),
            resolve_string: Box::new(|_, _| None),
        },
        fontdb: fontdb_if(may_have_text),
        ..usvg::Options::default()
    };
    if may_have_text && let Some(keep) = doc.map(stand_in_chars) {
        let usual = usvg::FontResolver::default_fallback_selector();
        opt.font_resolver.select_fallback = Box::new(move |c, used, db| {
            if keep.contains(&c) {
                usual(c, used, db)
            } else {
                None
            }
        });
    }
    opt
}

/// The font each text of an SVG names (the first of its list, not `serif`
/// and the like) with the text it's named on: all that's inside the
/// `text`, `tspan` or `textPath` naming it.
pub fn named_fonts(doc: &roxmltree::Document) -> Vec<(String, String)> {
    named_fonts_in(doc.root())
}

/// [`named_fonts`] of one element and what's inside it.
fn named_fonts_in(node: roxmltree::Node) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for n in node.descendants().filter(|n| {
        n.is_element() && matches!(n.tag_name().name(), "text" | "tspan" | "textPath")
    }) {
        let from_style = n.attribute("style").and_then(|st| {
            st.split(';').find_map(|d| {
                let (k, v) = d.split_once(':')?;
                (k.trim() == "font-family").then_some(v)
            })
        });
        let Some(list) = from_style.or(n.attribute("font-family")) else {
            continue;
        };
        let first = list.split(',').next().unwrap_or("").trim();
        let name = first.trim_matches(|c| c == '"' || c == '\'').trim();
        let generic = [
            "serif", "sans-serif", "monospace", "cursive", "fantasy", "system-ui",
        ];
        if name.is_empty() || generic.iter().any(|g| g.eq_ignore_ascii_case(name)) {
            continue;
        }
        let text: String = n
            .descendants()
            .filter(|t| t.is_text())
            .filter_map(|t| t.text())
            .collect();
        out.push((name.to_string(), text));
    }
    out
}

/// The characters that may still be drawn in a stand-in font: those of
/// text whose own font has none of its characters (or isn't here at all,
/// and is a stand-in already).
fn stand_in_chars(doc: &roxmltree::Document) -> std::collections::HashSet<char> {
    let db = fontdb();
    let mut keep = std::collections::HashSet::new();
    for (font, text) in named_fonts(doc) {
        let seen = |c: &char| !c.is_whitespace() && !c.is_control() && !is_unseen(*c);
        let here = db
            .query(&usvg::fontdb::Query {
                families: &[usvg::fontdb::Family::Name(&font)],
                ..Default::default()
            })
            .is_some();
        let lacks = font_lacks(&font, &text);
        let all: std::collections::HashSet<char> = text.chars().filter(seen).collect();
        if !here || lacks.len() == all.len() {
            keep.extend(all);
        }
    }
    keep
}

pub fn load(data: &[u8]) -> Result<Vec<Shape>> {
    Ok(load_with_tree(data)?.0)
}

/// [`load`], also handing back the parsed tree (reading an outline or a
/// transform later needn't parse the SVG again). The XML is parsed once,
/// for both usvg and the layer names.
pub fn load_with_tree(data: &[u8]) -> Result<(Vec<Shape>, usvg::Tree)> {
    let (shapes, tree, _) = load_with_tree_and(data, |_| ())?;
    Ok((shapes, tree))
}

/// An SVG's XML, parsed. Every parse of a drawing goes through here: a
/// file with a `<!DOCTYPE>` (Illustrator's, older Inkscape's, most of
/// Wikimedia's) is refused by the parser unless it's told otherwise, and
/// the document keeps that line, so each later parse meets it again.
pub fn parse_xml(text: &str) -> Result<roxmltree::Document<'_>, roxmltree::Error> {
    let opt = roxmltree::ParsingOptions {
        allow_dtd: true,
        ..Default::default()
    };
    roxmltree::Document::parse_with_options(text, opt)
}

/// [`load_with_tree`], also running `with_doc` over the parsed XML (so a
/// caller needing something else from it needn't parse it again). None
/// when the data wasn't plain XML (compressed, say).
pub fn load_with_tree_and<T>(
    data: &[u8],
    with_doc: impl FnOnce(&roxmltree::Document) -> T,
) -> Result<(Vec<Shape>, usvg::Tree, Option<T>)> {
    let clean = image_free_xml(data)?;
    let data = clean.as_ref();
    let parsed = std::str::from_utf8(data).ok().and_then(|text| {
        parse_xml(text).ok()
    });
    let (tree, layers, extra) = match &parsed {
        Some(doc) => {
            let may_have_text = doc
                .descendants()
                .any(|n| matches!(n.tag_name().name(), "text" | "image"));
            let opt = text_options(Some(doc), may_have_text);
            (
                tree_of(doc, &opt)?,
                layer_ids_in(doc),
                Some(with_doc(doc)),
            )
        }
        // Not plain UTF-8 XML (compressed, say): let usvg sort it out.
        None => (parse_tree(data)?, layer_ids(data), None),
    };
    let mut shapes = Vec::new();
    let ink = parsed.as_ref().map(inkstitch::stroke_settings).unwrap_or_default();
    let ctx = Inherit {
        ink: (!ink.is_empty()).then_some(&ink),
        ..Inherit::default()
    };
    walk(tree.root(), &ctx, &mut shapes);
    if let Some(s) = shapes.iter().find(|s| !within_reach(&s.geometry)) {
        anyhow::bail!(
            "{} reaches more than {:.0} m from the page, too far to be stitched; check its coordinates",
            if s.id.is_empty() { "an object".to_owned() } else { format!("the object \"{}\"", s.id) },
            FURTHEST / 10_000.0
        );
    }
    // (Which of the layers give settings, each looked at once.)
    let giving: std::collections::HashSet<&String> =
        layers.iter().filter(|l| Given::by(std::slice::from_ref(*l)).is_some()).collect();
    for (i, s) in shapes.iter_mut().enumerate() {
        if s.groups.iter().any(|g| giving.contains(g)) {
            s.layered.clone_from(&s.groups);
        }
        s.groups.retain(|g| !layers.contains(g));
        s.uid = i;
    }
    if let Some(doc) = &parsed {
        let guides: std::collections::HashMap<_, _> = doc
            .descendants()
            .filter_map(|n| {
                Some((
                    n.attribute("id")?,
                    n.attribute(crate::stitch::satin_guides::ATTR)?,
                ))
            })
            .collect();
        for s in &mut shapes {
            if s.part != Part::Fill {
                continue;
            }
            if let Some(text) = guides.get(s.id.as_str()) {
                let (outline, frame) = match tree.node_by_id(&s.id) {
                    Some(usvg::Node::Path(p)) => {
                        let t = p.abs_transform();
                        let frame = [
                            t.sx as f64 * PX_TO_UNITS,
                            t.ky as f64 * PX_TO_UNITS,
                            t.kx as f64 * PX_TO_UNITS,
                            t.sy as f64 * PX_TO_UNITS,
                            t.tx as f64 * PX_TO_UNITS,
                            t.ty as f64 * PX_TO_UNITS,
                        ];
                        (crate::bezier::from_usvg(p.data(), frame), frame)
                    }
                    _ => (Vec::new(), crate::geom::IDENTITY),
                };
                s.satin_guides = Some(crate::stitch::satin_guides::SatinGuides::read_in_frame(
                    text, outline, frame,
                ));
            }
        }
    }
    // Saved sewing order (`o=N`) wins over document order.
    if shapes.iter().any(|s| s.params.order.is_some()) {
        shapes.sort_by_key(|s| s.params.order.unwrap_or(u32::MAX));
    }
    Ok((shapes, tree, extra))
}

/// The furthest from the page an object can be, units: 100 m. Only a
/// mistake in a file is further, and planning stitches that far would
/// take more memory than there is.
const FURTHEST: f64 = 1e6;

/// Whether every point is a number, and no further than [`FURTHEST`].
fn within_reach(geometry: &Geometry) -> bool {
    // (A NaN is neither less nor more.)
    let near = |pts: &Polyline| pts.iter().all(|p| p.x.abs() <= FURTHEST && p.y.abs() <= FURTHEST);
    match geometry {
        Geometry::Fill { rings, .. } => rings.iter().all(near),
        Geometry::Stroke { lines, width } => *width <= FURTHEST && lines.iter().all(|(l, _)| near(l)),
    }
}

/// What an id says of an object that takes no settings from the groups it's
/// in (`stroke.inherit=0`: of a filled shape's outline). It's written where
/// something a group gives was turned off on one object in it, as most
/// settings are off by not being mentioned.
pub(crate) const OWN_ONLY: &str = "inherit=0";

fn own_only(id: &str, outline: bool) -> bool {
    id.contains("inherit")
        && crate::params::decode_illustrator_id(id)
            .split([' ', '_', ',', ';'])
            .filter_map(|t| if outline { t.strip_prefix("stroke.") } else { Some(t) })
            .any(|t| t == OWN_ONLY)
}

/// The settings groups give what's in them.
#[derive(Clone, Default, PartialEq)]
pub(crate) struct Given {
    /// Unprefixed tokens (apply to fills, and to strokes of stroke-only elements).
    base: Params,
    /// `stroke.` tokens.
    stroke: Params,
}

impl Given {
    /// What the groups with these ids give, the outermost first. None:
    /// nothing.
    pub(crate) fn by(groups: &[String]) -> Option<Given> {
        let given = groups.iter().fold(Given::default(), |g, id| g.with(id));
        (given != Given::default()).then_some(given)
    }

    /// With the settings of a group (or a filled element) in them.
    fn with(&self, id: &str) -> Given {
        let none = Given::default();
        let from = if own_only(id, false) { &none } else { self };
        Given {
            base: from.base.merged(&Params::parse_part(id, false)),
            stroke: from.stroke.merged(&stroke_only(id)),
        }
    }

    /// The settings of an element's line, which is the outline of its shape
    /// if it's `filled`. `ink` is what Ink/Stitch says of the line.
    fn line(&self, id: &str, filled: bool, ink: Option<&Params>) -> Params {
        // On an element that also has a fill, its unprefixed settings are
        // the fill's (the outline's are the `stroke.` ones, which is how
        // they're saved): an outline keeps its own thread and density
        // whatever its shape is given. What groups give still reaches both,
        // but for the stitch type. (Only where a filled shape was made of
        // the element: a line has a fill by SVG's default and nothing to
        // fill, and its settings are the line's, as they're saved.)
        // Ink/Stitch's settings for the line sit under the element's own
        // (ZigZag writes its settings into the id when it saves).
        let none = Given::default();
        let from = if own_only(id, filled) { &none } else { self };
        let under = |p: &Params| ink.map_or_else(|| p.clone(), |ink| p.merged(ink));
        if filled {
            let base = Params {
                kind: None,
                ..from.base.clone()
            };
            let own = under(&from.stroke).merged(&stroke_only(id));
            return Params {
                keep: own.keep,
                via: own.via.clone(),
                ..base.merged(&own)
            };
        }
        let base = under(&from.base).merged(&Params::parse_part(id, false));
        let own = from.stroke.merged(&stroke_only(id));
        Params {
            // A route and a fixed sewing position belong to the element's
            // own sewn part. On a stroke-only path both are unprefixed.
            keep: own.keep.or(base.keep),
            via: own.via.clone().or_else(|| base.via.clone()),
            ..base.merged(&own)
        }
    }

    /// Whether these add anything to what `words`, an id's, say of an
    /// element's `part`: what it's to be sewn without.
    pub(crate) fn add_to(&self, words: &str, part: Part, filled: bool) -> bool {
        let read = |given: &Given| {
            let p = match part {
                Part::Fill => given.with(words).base,
                Part::Stroke => given.line(words, filled, None),
            };
            Params {
                // (No cut before it said and none mentioned are the same,
                // and what's in a layer called "Photo" isn't a photo.)
                trim_before: p.trim_before.filter(|&on| on),
                kind: p.kind.filter(|&k| k != Kind::Photo),
                ..p
            }
        };
        let (mut with, without) = (read(self), read(&Given::default()));
        // (When each is sewn is said of every object, or it's as it would
        // be read: see `Document::render_xml`.)
        if without.order.is_none() {
            with.order = None;
        }
        with.tokens() != without.tokens()
    }

    /// When these say a `part` is sewn, if they do.
    pub(crate) fn order(&self, part: Part) -> Option<u32> {
        self.stroke.order.filter(|_| part == Part::Stroke).or(self.base.order)
    }
}

/// What enclosing groups pass down.
#[derive(Clone, Default)]
struct Inherit<'a> {
    given: Given,
    label: &'a str,
    groups: Vec<String>,
    /// Ink/Stitch's settings for lines, by element id
    /// ([`inkstitch::stroke_settings`]).
    ink: Option<&'a std::collections::HashMap<String, Params>>,
}

impl<'a> Inherit<'a> {
    fn child(&self, id: &'a str) -> Inherit<'a> {
        Inherit {
            groups: self.groups.clone(),
            given: self.given.with(id),
            // Auto-assigned ids (`tl-N`) and pure settings carry no name; keep the layer's.
            label: if name_words(id).is_empty() {
                self.label
            } else {
                id
            },
            ink: self.ink,
        }
    }
}

/// Only the `stroke.`-prefixed tokens of an id.
fn stroke_only(id: &str) -> Params {
    let decoded = crate::params::decode_illustrator_id(id);
    let toks: Vec<&str> = decoded
        .split([' ', '_', ',', ';'])
        .filter(|t| t.to_ascii_lowercase().starts_with("stroke."))
        .collect();
    Params::parse_part(&toks.join(" "), true)
}

fn walk(group: &usvg::Group, inherited: &Inherit, out: &mut Vec<Shape>) {
    let mut ctx = inherited.child(group.id());
    if !group.id().is_empty() && !is_wrapper_group(group.id()) {
        ctx.groups.push(group.id().to_string());
    }
    if ctx.given.base.kind == Some(Kind::Skip) && ctx.given.stroke.kind.is_none() {
        return;
    }
    for node in group.children() {
        match node {
            usvg::Node::Group(g) => walk(g, &ctx, out),
            usvg::Node::Path(p) => import_path(p, &ctx, out),
            usvg::Node::Text(t) => import_text(t, &ctx, out),
            usvg::Node::Image(_) => {}
        }
    }
}

/// Where a transform takes the origin, in units.
fn origin_of(ts: usvg::Transform) -> P {
    P::new(ts.tx as f64 * PX_TO_UNITS, ts.ty as f64 * PX_TO_UNITS)
}

fn paint_color(paint: &usvg::Paint) -> [u8; 3] {
    match paint {
        usvg::Paint::Color(c) => [c.red, c.green, c.blue],
        usvg::Paint::LinearGradient(g) => stop_color(g.stops()),
        usvg::Paint::RadialGradient(g) => stop_color(g.stops()),
        usvg::Paint::Pattern(_) => [0, 0, 0],
    }
}

fn stop_color(stops: &[usvg::Stop]) -> [u8; 3] {
    stops
        .first()
        .map(|s| [s.color().red, s.color().green, s.color().blue])
        .unwrap_or([0, 0, 0])
}

fn fill_rule(r: usvg::FillRule) -> FillRule {
    match r {
        usvg::FillRule::NonZero => FillRule::NonZero,
        usvg::FillRule::EvenOdd => FillRule::EvenOdd,
    }
}

fn import_path(path: &usvg::Path, inherited: &Inherit, out: &mut Vec<Shape>) {
    if !path.is_visible() {
        return;
    }
    let ctx = inherited.child(path.id());
    let ink = inherited.ink.and_then(|m| m.get(path.id()));
    let ts = path.abs_transform();
    let origin = origin_of(ts);
    // Uniform scale of the transform, for stroke widths.
    let scale = ((ts.sx * ts.sy - ts.kx * ts.ky).abs() as f64).sqrt();
    let fill = path.fill().filter(|f| f.opacity().get() > 0.0);
    let stroke = path.stroke().filter(|s| s.opacity().get() > 0.0);
    // Defer flattening a stroke-only path until its stitch type is known.
    let subpaths = fill.map(|_| flatten_path(path.data(), ts));
    // Whether the element's fill became an object.
    let mut filled = false;

    if let (Some(f), Some(subpaths)) = (fill, &subpaths) {
        let rings: Vec<Polyline> = subpaths
            .iter()
            .map(|(pts, _)| pts.clone())
            .filter(|r| r.len() >= 3)
            .collect();
        if !rings.is_empty() {
            let params = Params {
                kind: Some(ctx.given.base.kind.unwrap_or(Kind::Fill)),
                ..ctx.given.base.clone()
            };
            filled = push(
                out,
                path.id(),
                Part::Fill,
                &ctx,
                paint_color(f.paint()),
                Geometry::Fill {
                    rings,
                    rule: fill_rule(f.rule()),
                },
                params,
            )
            .map(|made| made.origin = origin)
            .is_some();
        }
    }
    if let Some(s) = stroke {
        let params = inherited.given.line(path.id(), filled, ink);
        let width = params
            .width
            .map(|w| w * 10.0)
            .unwrap_or(s.width().get() as f64 * scale * PX_TO_UNITS);
        let kind = match params.kind {
            Some(Kind::Fill) | None => {
                if width >= 10.0 {
                    Kind::Satin
                } else {
                    Kind::Run
                }
            }
            Some(Kind::Contour | Kind::Applique) => Kind::Run,
            Some(k) => k,
        };
        let params = Params {
            kind: Some(kind),
            ..params
        };
        // (With a filled shape too, it's that shape's outline.)
        let outline = filled;
        // Ink/Stitch manual placement uses nodes, even on a curve. Keep
        // the flattened path for the fill and for non-manual overrides.
        let lines = if kind == Kind::Manual && ink.is_some_and(|p| p.kind == Some(Kind::Manual)) {
            path_points(path.data(), ts, true)
        } else {
            subpaths.unwrap_or_else(|| flatten_path(path.data(), ts))
        };
        if lines.is_empty() {
            return;
        }
        // Open ripples need two rails. A single Ink/Stitch guide or a
        // closed path keeps its visible running line.
        let mut params = params;
        if kind == Kind::Ripple && (lines.len() < 2 || lines.iter().take(2).any(|(_, closed)| *closed)) {
            params.kind = Some(Kind::Run);
        }
        if let Some(made) = push(
            out,
            path.id(),
            Part::Stroke,
            &ctx,
            paint_color(s.paint()),
            Geometry::Stroke { lines, width },
            params,
        ) {
            made.outline = outline;
            made.origin = origin;
        }
    }
}

/// Text becomes one object: all glyph outlines in one fill.
fn import_text(text: &usvg::Text, inherited: &Inherit, out: &mut Vec<Shape>) {
    let ctx = inherited.child(text.id());
    // In a BX font (see [`crate::formats::bx`]), its letters are stitches
    // already: sewn as they are. Its outline is the letters' outlines.
    if let Some(laid) = crate::formats::bx::lay_out(text) {
        let color = text
            .chunks()
            .first()
            .and_then(|c| c.spans().first())
            .and_then(|s| s.fill())
            .map(|f| paint_color(f.paint()))
            .unwrap_or([0, 0, 0]);
        let origin = origin_of(text.abs_transform());
        let stitches = crate::edited::Stitches::at_origin(&laid.runs, origin);
        if stitches.is_some() && !laid.outlines.is_empty() {
            let params = Params {
                kind: Some(ctx.given.base.kind.unwrap_or(Kind::Fill)),
                ..ctx.given.base.clone()
            };
            let geometry = Geometry::Fill {
                rings: laid.outlines,
                rule: FillRule::NonZero,
            };
            if let Some(made) = push(out, text.id(), Part::Fill, &ctx, color, geometry, params) {
                made.origin = origin;
                made.stitches = stitches;
            }
        }
        return;
    }
    let mut rings = Vec::new();
    let mut color = None;
    // (Flattened glyph paths carry their whole transform, the text's
    // included: usvg 0.50 made it absolute.)
    collect_glyphs(text.flattened(), &mut rings, &mut color);
    if !rings.is_empty() {
        let mut params = Params {
            kind: Some(ctx.given.base.kind.unwrap_or(Kind::Fill)),
            ..ctx.given.base.clone()
        };
        // A single-line font (for running stitch: Hershey, the EMS fonts)
        // draws each stroke out and back along itself, as a font's
        // outlines have to be closed: its letters are lines, not areas.
        let lines: Option<Vec<(Polyline, bool)>> = rings
            .iter()
            .map(|r| retraced(r).map(|l| (l, false)))
            .collect();
        let geometry = match lines {
            Some(lines) => {
                // (Sewn along the line: a run, unless a stitch that follows
                // a line was asked for, satin say, a narrow column.)
                if matches!(
                    params.kind,
                    Some(
                        Kind::Fill
                            | Kind::Contour
                            | Kind::Applique
                            | Kind::Meander
                            | Kind::Ripple
                            | Kind::Cross
                            | Kind::Tartan
                            | Kind::Motif
                    )
                ) {
                    params.kind = Some(Kind::Run);
                }
                Geometry::Stroke {
                    lines,
                    width: params.width.map(|w| w * 10.0).unwrap_or(SINGLE_LINE_SATIN),
                }
            }
            None => Geometry::Fill {
                // (A stray line among outlines has no area to sew.)
                rings: rings.into_iter().filter(|r| r.len() >= 3).collect(),
                rule: FillRule::NonZero,
            },
        };
        if let Some(made) = push(
            out,
            text.id(),
            Part::Fill,
            &ctx,
            color.unwrap_or([0, 0, 0]),
            geometry,
            params,
        ) {
            made.origin = origin_of(text.abs_transform());
        }
    }
}

/// How wide a single-line font's strokes are sewn as satin, units.
const SINGLE_LINE_SATIN: f64 = 8.0;

/// The line a glyph contour traces out and back along (a single-line
/// font's stroke), or None for an outline around an area. A contour whose
/// points come back the way they went: `a b c b` is the line `a b c`.
fn retraced(ring: &[P]) -> Option<Polyline> {
    let n = ring.len();
    if n < 2 {
        return None;
    }
    // (Within 0.05 mm: the way back is flattened from the same curves.)
    let ok = (1..n).all(|i| ring[i].dist(ring[n - i]) < 0.5);
    ok.then(|| ring[..=n / 2].to_vec())
}

pub(crate) fn collect_glyphs(g: &usvg::Group, rings: &mut Vec<Polyline>, color: &mut Option<[u8; 3]>) {
    for node in g.children() {
        match node {
            usvg::Node::Group(g) => collect_glyphs(g, rings, color),
            usvg::Node::Path(p) => {
                if let Some(f) = p.fill() {
                    color.get_or_insert(paint_color(f.paint()));
                    let ts = p.abs_transform();
                    rings.extend(
                        flatten_path(p.data(), ts)
                            .into_iter()
                            .map(|(r, _)| r)
                            .filter(|r| r.len() >= 2),
                    );
                }
            }
            _ => {}
        }
    }
}

fn push<'a>(
    out: &'a mut Vec<Shape>,
    id: &str,
    part: Part,
    ctx: &Inherit,
    paint: [u8; 3],
    geometry: Geometry,
    params: Params,
) -> Option<&'a mut Shape> {
    if params.kind == Some(Kind::Skip) && id.is_empty() {
        return None;
    }
    let params = match geometry {
        Geometry::Fill { .. } => params.ripple_as_contour(),
        Geometry::Stroke { .. } => params,
    };
    out.push(Shape {
        id: id.to_string(),
        part,
        label: ctx.label.to_string(),
        color: params.thread.unwrap_or(paint),
        paint,
        geometry,
        params,
        uid: 0,
        groups: ctx.groups.clone(),
        layered: Vec::new(),
        outline: false,
        origin: P::default(),
        joined: Vec::new(),
        stitches: None,
        photo: None,
        satin_guides: None,
    });
    out.last_mut()
}

/// Flatten a path into polylines in embroidery units. Returns (points, closed).
pub fn flatten_path(
    data: &usvg::tiny_skia_path::Path,
    ts: usvg::Transform,
) -> Vec<(Polyline, bool)> {
    path_points(data, ts, false)
}

fn path_points(
    data: &usvg::tiny_skia_path::Path,
    ts: usvg::Transform,
    nodes_only: bool,
) -> Vec<(Polyline, bool)> {
    // Apply the affine transform in f64 for accuracy.
    let map = |p: usvg::tiny_skia_path::Point| {
        let (x, y) = (p.x as f64, p.y as f64);
        let nx = ts.sx as f64 * x + ts.kx as f64 * y + ts.tx as f64;
        let ny = ts.ky as f64 * x + ts.sy as f64 * y + ts.ty as f64;
        P::new(nx * PX_TO_UNITS, ny * PX_TO_UNITS)
    };
    let mut out = Vec::new();
    let mut cur: Polyline = Vec::new();
    let mut start = P::default();
    for seg in data.segments() {
        // A segment right after `Close` continues from the subpath start.
        if cur.is_empty() && !matches!(seg, PathSegment::MoveTo(_) | PathSegment::Close) {
            cur.push(start);
        }
        match seg {
            PathSegment::MoveTo(p) => {
                if cur.len() >= 2 {
                    out.push((std::mem::take(&mut cur), false));
                }
                cur.clear();
                start = map(p);
                cur.push(start);
            }
            PathSegment::LineTo(p) => cur.push(map(p)),
            PathSegment::QuadTo(_, p) | PathSegment::CubicTo(_, _, p) if nodes_only => {
                cur.push(map(p));
            }
            PathSegment::QuadTo(p1, p2) => {
                let p0 = *cur.last().unwrap_or(&start);
                flatten_quad(p0, map(p1), map(p2), FLATTEN_TOL, &mut cur);
            }
            PathSegment::CubicTo(p1, p2, p3) => {
                let p0 = *cur.last().unwrap_or(&start);
                flatten_cubic(p0, map(p1), map(p2), map(p3), FLATTEN_TOL, &mut cur);
            }
            PathSegment::Close => {
                if cur.len() >= 2 {
                    if cur.last().unwrap().dist(start) < 1e-6 {
                        cur.pop();
                    }
                    out.push((std::mem::take(&mut cur), true));
                }
                cur.clear();
            }
        }
    }
    if cur.len() >= 2 {
        out.push((cur, false));
    }
    out
}

/// An editable path (design units) flattened the way [`flatten_path`]
/// flattens it once it's written into the SVG: what its shapes' geometry
/// will be, without the round trip through the file.
pub fn flatten_bez(path: &crate::bezier::BezPath) -> Vec<(Polyline, bool)> {
    let mut out = Vec::new();
    for sp in path {
        let Some(first) = sp.anchors.first() else {
            continue;
        };
        let mut cur: Polyline = vec![first.p];
        for (a, b) in sp.segments() {
            let c = sp.cubic(a, b);
            if c[1] == c[0] && c[2] == c[3] {
                cur.push(c[3]);
            } else {
                flatten_cubic(c[0], c[1], c[2], c[3], FLATTEN_TOL, &mut cur);
            }
        }
        if cur.len() < 2 {
            continue;
        }
        if sp.closed && cur.last().unwrap().dist(first.p) < 1e-6 {
            cur.pop();
        }
        out.push((cur, sp.closed));
    }
    out
}

/// Bounds of all shape geometry, units.
pub fn shapes_bounds(shapes: &[Shape]) -> crate::geom::Bounds {
    let mut b = crate::geom::Bounds::empty();
    for s in shapes {
        s.geometry.points().for_each(|&p| b.add(p));
    }
    b
}

/// Translate shapes so their combined bounds are centered on the origin (hoop center).
pub fn center_shapes(shapes: &mut [Shape]) {
    let c = shapes_bounds(shapes).center();
    for s in shapes {
        s.origin = s.origin - c;
        if let Some(g) = &mut s.satin_guides {
            g.transform(crate::geom::translation(-c));
        }
        match &mut s.geometry {
            Geometry::Fill { rings, .. } => rings.iter_mut().flatten().for_each(|p| *p = *p - c),
            Geometry::Stroke { lines, .. } => lines
                .iter_mut()
                .flat_map(|(l, _)| l)
                .for_each(|p| *p = *p - c),
        }
    }
}

/// The name words of an id: setting tokens, auto-assigned `tl…` ids and `#N`
/// uniqueness suffixes removed. "sun_fill_a=-30_#2" → "sun".
pub fn name_words(id: &str) -> Vec<String> {
    let decoded = crate::params::decode_illustrator_id(id);
    if decoded.starts_with("tl-") {
        return Vec::new();
    }
    decoded
        .split([' ', '_', ',', ';'])
        // `#N` tokens are uniqueness suffixes added on save.
        .filter(|t| !t.is_empty() && !crate::params::is_param_token(t) && !t.starts_with('#'))
        .map(str::to_string)
        .collect()
}

/// Readable labels for all shapes: name words, "Shape N" fallback, and an
/// "(outline)" suffix for the stroke of an element that also has a fill.
pub fn display_names(shapes: &[Shape]) -> Vec<String> {
    let fill_ids: std::collections::HashSet<&str> = shapes
        .iter()
        .filter(|s| s.part == Part::Fill && !s.id.is_empty())
        .map(|s| s.id.as_str())
        .collect();
    shapes
        .iter()
        .map(|s| {
            let words = name_words(&s.label);
            let base = if words.is_empty() {
                format!("Shape {}", s.uid + 1)
            } else {
                words.join(" ")
            };
            let has_fill_sibling =
                s.part == Part::Stroke && !s.id.is_empty() && fill_ids.contains(s.id.as_str());
            if has_fill_sibling {
                format!("{base} (outline)")
            } else {
                base
            }
        })
        .collect::<Vec<String>>()
        .into_iter()
        .scan(
            std::collections::HashMap::<String, usize>::new(),
            |seen, name| {
                let n = seen.entry(name.clone()).or_insert(0);
                *n += 1;
                Some(if *n == 1 {
                    name
                } else {
                    format!("{name} ({n})")
                })
            },
        )
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A layer isn't a group, but what its name says still reaches what's in
    /// it, and turned off on one of those it stays off.
    #[test]
    fn what_a_layer_gives_can_be_turned_off() {
        use crate::document::Document;
        for layer in ["", "data-name=\"Layer 1\"", "inkscape:groupmode=\"layer\""] {
            let svg = format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:inkscape="http://www.inkscape.org/namespaces/inkscape" width="80mm" height="80mm" viewBox="0 0 80 80"><g id="flowers_trim_trimbefore" {layer}><g id="leaves"><rect id="leaf" x="4" y="2" width="20" height="15" fill="#0000c8"/><path id="stem" d="M5 40H60" fill="none" stroke="#080" stroke-width="0.4"/></g></g></svg>"##
            );
            let mut doc = Document::from_svg(&svg, "t", None).unwrap();
            assert_eq!(doc.shapes[0].groups.contains(&"flowers_trim_trimbefore".to_owned()), layer.is_empty());
            for s in &mut doc.shapes {
                assert_eq!((s.params.trim, s.params.trim_before), (Some(true), Some(true)), "{layer}");
                s.params.trim = None;
                s.params.trim_before = s.trim_before_setting(false);
            }
            let back = Document::from_svg(&doc.to_svg().unwrap(), "t", None).unwrap();
            for s in &back.shapes {
                assert_eq!(s.params.trim, None, "{layer} {}", s.id);
                assert_ne!(s.params.trim_before, Some(true), "{layer} {}", s.id);
            }
        }
    }

    /// With no system fonts at all, the ones that come with ZigZag stand in
    /// for a font that isn't here.
    #[test]
    fn an_object_impossibly_far_away_is_refused_by_name() {
        let at = |x: &str| {
            format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100"><path id="stray" d="M0 0L{x} 5" fill="none" stroke="red" stroke-width="2"/></svg>"#
            )
        };
        assert!(load(at("9000").as_bytes()).is_ok(), "nine metres is only big");
        for x in ["1e8", "-1e20", "1e30"] {
            let e = load(at(x).as_bytes()).unwrap_err().to_string();
            assert!(e.contains("stray"), "{x}: {e}");
        }
    }

    #[test]
    fn a_font_that_isnt_here_always_has_a_stand_in() {
        use usvg::fontdb::{Database, Family, Query};
        let mut db = Database::new();
        for f in font_files(&bundled_font_dir().unwrap()) {
            db.load_font_file(f).unwrap();
        }
        let found = |db: &Database, f: Family| {
            let id = db.query(&Query { families: &[f], ..Default::default() })?;
            Some(db.face(id)?.families[0].0.clone())
        };
        db.set_serif_family("No Such Serif");
        db.set_sans_serif_family("No Such Sans");
        assert!(found(&db, Family::Serif).is_none() && found(&db, Family::SansSerif).is_none());
        set_stand_ins(&mut db);
        assert_eq!(found(&db, Family::Serif).as_deref(), Some("Oswald"));
        assert_eq!(found(&db, Family::SansSerif).as_deref(), Some("Oswald"));
        // One that's here already stays.
        db.set_serif_family("Graduate");
        set_stand_ins(&mut db);
        assert_eq!(found(&db, Family::Serif).as_deref(), Some("Graduate"));
    }

    #[test]
    fn names_keep_numbers_and_drop_settings() {
        assert_eq!(name_words("wave 1 satin w=2.4"), vec!["wave", "1"]);
        assert_eq!(name_words("sun_fill_a_x3D_-30_#2"), vec!["sun"]);
        assert!(name_words("tl-12").is_empty());
    }

    #[test]
    fn bytes_may_have_text_ignores_css_and_ids_and_catches_tags() {
        assert!(!bytes_may_have_text(
            br#"<svg><style type="text/css">.a{fill:red}</style><rect id="texture" width="10" height="10"/></svg>"#
        ));
        assert!(!bytes_may_have_text(
            br#"<svg><path id="image_frame" d="M0 0 L10 10"/></svg>"#
        ));
        assert!(bytes_may_have_text(b"<svg><text>Hi</text></svg>"));
        assert!(bytes_may_have_text(b"<svg><svg:text>Hi</svg:text></svg>"));
        assert!(bytes_may_have_text(b"<svg><image href='a.svg'/></svg>"));
        assert!(bytes_may_have_text(b"<svg><svg:image href='a.svg'/></svg>"));
        assert!(bytes_may_have_text(&[0x1f, 0x8b, 0x08]));
    }

    /// A machine file brought into Inkscape by Ink/Stitch: one line whose
    /// every node is a needle point, 8 mm apart.
    const INKSTITCH: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:inkstitch="http://inkstitch.org/namespace" width="60mm" height="20mm" viewBox="0 0 60 20">
  <g id="__color_block_0__">
    <path id="ID" style="fill:none;stroke:#00d66c;stroke-width:0.4" inkstitch:stroke_method="manual_stitch" inkstitch:running_stitch_length_mm="1.5" d="M 5 5 L 13 5 L 13 13 L 21 13 L 21 5 L 29 5"/>
  </g>
</svg>"##;

    #[test]
    fn manual_ink_stitch_curves_sew_transformed_nodes_only() {
        let svg = INKSTITCH
            .replace("ID", "line1")
            .replace(
                "M 5 5 L 13 5 L 13 13 L 21 13 L 21 5 L 29 5",
                "M5 5 C5 16 9 16 9 5 M15 5 Q16 9 18 5 L18 8 Z",
            )
            .replace("<path ", r#"<path transform="scale(1.5)" "#);
        let read = |xml: &str| crate::document::Document::from_svg(xml, "manual", None).unwrap();
        let doc = read(&svg);
        for d in [doc.clone(), read(&doc.to_svg().unwrap())] {
            let Geometry::Stroke { lines, .. } = &d.shapes[0].geometry else {
                panic!()
            };
            assert_eq!(lines.len(), 2);
            assert_eq!((lines[0].0.len(), lines[0].1), (2, false));
            assert_eq!((lines[1].0.len(), lines[1].1), (3, true));
            let delta = lines[0].0[1] - lines[0].0[0];
            assert!((delta - P::new(60., 0.)).len() < 0.01);
            assert_eq!(d.plan().per_shape, [6]);
        }
        let run = read(&svg.replace("line1", "line1_run"));
        let Geometry::Stroke { lines, .. } = &run.shapes[0].geometry else {
            panic!()
        };
        assert!(lines[0].0.len() > 2);
    }

    #[test]
    fn ink_stitch_manual_lines_keep_their_needle_points() {
        let shapes = load(INKSTITCH.replace("ID", "object1").as_bytes()).unwrap();
        assert_eq!(shapes.len(), 1);
        assert_eq!(shapes[0].params.kind, Some(Kind::Manual));
        let doc = crate::document::Document::from_svg(
            &INKSTITCH.replace("ID", "object1"),
            "gecko",
            None,
        )
        .unwrap();
        let plan = doc.plan();
        let longest = plan
            .blocks
            .iter()
            .flat_map(|b| &b.runs)
            .flat_map(|r| r.pts.windows(2).map(|w| w[0].dist(w[1])))
            .fold(0.0, f64::max);
        assert!((longest - 80.0).abs() < 0.5, "longest stitch {longest} units, not 8 mm");
    }

    #[test]
    fn zigzags_own_settings_win_over_ink_stitchs() {
        // Made a run in ZigZag, which wrote it into the id.
        let shapes = load(INKSTITCH.replace("ID", "object1_run").as_bytes()).unwrap();
        assert_eq!(shapes[0].params.kind, Some(Kind::Run));
        assert_eq!(shapes[0].params.len, None);
        // A running stitch keeps Ink/Stitch's length unless the id has one.
        let run = INKSTITCH.replace("manual_stitch", "running_stitch");
        let shapes = load(run.replace("ID", "object1").as_bytes()).unwrap();
        assert_eq!((shapes[0].params.kind, shapes[0].params.len), (Some(Kind::Run), Some(1.5)));
        let shapes = load(run.replace("ID", "object1_l=3").as_bytes()).unwrap();
        assert_eq!(shapes[0].params.len, Some(3.0));
        // On a filled shape, it's the outline's.
        let filled = run.replace("fill:none", "fill:#ff0000").replace("ID", "object1");
        let shapes = load(filled.as_bytes()).unwrap();
        let line = shapes.iter().find(|s| s.part == Part::Stroke).unwrap();
        let area = shapes.iter().find(|s| s.part == Part::Fill).unwrap();
        assert_eq!((line.params.kind, line.params.len), (Some(Kind::Run), Some(1.5)));
        assert_eq!(area.params.len, None);
    }
}

#[cfg(test)]
mod added_fonts_tests {
    use super::*;

    #[test]
    fn fonts_added_after_launch_are_there_for_whatever_is_parsed_next() {
        // Any installed font file, copied where the app would keep downloads.
        let Some(src) = fontdb().faces().find_map(|f| match &f.source {
            usvg::fontdb::Source::File(p) if p.extension().is_some_and(|e| e == "ttf") => {
                Some(p.clone())
            }
            _ => None,
        }) else {
            return; // no font files on this machine
        };
        let dir = std::env::temp_dir().join(format!("zigzag-fonts-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let copy = dir.join("downloaded.ttf");
        std::fs::copy(&src, &copy).unwrap();
        let junk = dir.join("not-a-font.ttf");
        std::fs::write(&junk, b"hello").unwrap();

        let before = fontdb().len();
        assert_eq!(add_fonts(std::slice::from_ref(&junk)), 0);
        assert_eq!(fontdb().len(), before);
        let added = add_fonts(&[copy.clone()]);
        assert!(added > 0);
        assert_eq!(fontdb().len(), before + added);
        assert!(
            fontdb()
                .faces()
                .any(|f| matches!(&f.source, usvg::fontdb::Source::File(p) if p == &copy))
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The fonts that come with ZigZag are there with nothing installed
    /// (from the source tree's `fonts` in a debug build).
    #[test]
    fn the_bundled_fonts_are_there() {
        if std::env::var_os("ZIGZAG_FONT_DIR").is_some() {
            return;
        }
        let fams = crate::document::font_families();
        for f in ["Bebas Neue", "Sacramento", "Hershey Sans", "Relief SingleLine"] {
            assert!(fams.iter().any(|n| n == f), "{f} isn't there");
        }
    }

    fn text_in(font: &str, id: &str, text: &str) -> Vec<Shape> {
        let svg = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="80mm" height="40mm" viewBox="0 0 80 40"><text id="{id}" x="4" y="28" font-family="{font}" font-size="21" fill="#000000">{text}</text></svg>"##
        );
        load(svg.as_bytes()).unwrap()
    }

    #[test]
    fn a_word_of_one_straight_stroke_is_lettering_too() {
        if std::env::var_os("ZIGZAG_FONT_DIR").is_some() {
            return;
        }
        for font in ["Hershey Sans", "EMS Readability"] {
            for text in ["I", "l", "-", "--"] {
                let s = text_in(font, "fill", text);
                assert_eq!(s.len(), 1, "{font} {text:?}");
                assert!(s[0].is_single_line(), "{font} {text:?}");
                let Geometry::Stroke { lines, .. } = &s[0].geometry else {
                    panic!("lines")
                };
                assert_eq!(lines.len(), text.len(), "{font} {text:?}");
            }
        }
        // The same stroke where it is in a longer word.
        let tall = |text: &str| {
            let b = shapes_bounds(&text_in("Hershey Sans", "fill", text));
            (b.min.y, b.max.y)
        };
        assert_eq!(tall("I"), tall("II"));
        // However the text says it has no stroke, and beside other text.
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="80mm" height="40mm" viewBox="0 0 80 40">
            <text id="a" x="4" y="28" font-family="Hershey Sans" font-size="21" stroke="none" style="fill:#f00;stroke:none">I</text>
            <text id="b" x="14" y="28" font-family="Hershey Sans" font-size="21">H</text>
            <text id="c" x="34" y="28" font-family="Hershey Sans" font-size="21"
              stroke="none"><tspan>-</tspan></text>
            <text id="d" x="44" y="28" font-family="Hershey Sans" font-size="21"> </text>
        </svg>"##;
        let s = load(svg.as_bytes()).unwrap();
        assert_eq!(s.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["a", "b", "c"]);
        assert_eq!(s[0].color, [255, 0, 0]);
        // Text left out for another reason isn't read again.
        let doc = parse_xml(svg).unwrap();
        let hidden = svg.replace("<text ", r#"<text display="none" "#).replace(">I<", ">H<").replace(">-<", ">x<");
        let hidden = parse_xml(&hidden).unwrap();
        let opt = text_options(Some(&doc), true);
        let tree = usvg::Tree::from_xmltree(&hidden, &opt).unwrap();
        assert!(with_flat_text_stroked(&hidden, &tree).is_none());
    }

    /// A single-line font's letters are lines (each stroke drawn out and
    /// back, as a font has to), sewn as a run; an ordinary font's are
    /// areas.
    #[test]
    fn single_line_lettering_is_lines() {
        if std::env::var_os("ZIGZAG_FONT_DIR").is_some() {
            return;
        }
        let s = text_in("Hershey Sans", "fill", "HAx");
        assert_eq!(s.len(), 1);
        let Geometry::Stroke { lines, .. } = &s[0].geometry else {
            panic!("not lines: {:?}", s[0].geometry);
        };
        // H 3 strokes, A 3, x 2.
        assert_eq!(lines.len(), 8);
        assert_eq!(s[0].params.kind, Some(Kind::Run));
        // (Satin asked for: a narrow column along each stroke.)
        assert_eq!(text_in("Hershey Sans", "satin", "H")[0].params.kind, Some(Kind::Satin));
        let b = text_in("Bebas Neue", "fill", "H");
        assert!(matches!(b[0].geometry, Geometry::Fill { .. }));
        // A plain outline is never taken for a line.
        assert!(retraced(&[P::new(0.0, 0.0), P::new(10.0, 0.0), P::new(10.0, 10.0)]).is_none());
        assert_eq!(
            retraced(&[P::new(0.0, 0.0), P::new(10.0, 0.0), P::new(10.0, 10.0), P::new(10.0, 0.0)]),
            Some(vec![P::new(0.0, 0.0), P::new(10.0, 0.0), P::new(10.0, 10.0)])
        );
    }

    /// A character the font hasn't got is found, and is left as the font's
    /// missing-character box with the letters round it still the font's
    /// (not the whole text set in another font that has it); and a full
    /// stop or the dot of an i, short as its stroke is, is sewn.
    #[test]
    fn a_missing_character_is_found_and_dots_are_sewn() {
        if std::env::var_os("ZIGZAG_FONT_DIR").is_some() {
            return;
        }
        assert_eq!(font_lacks("Hershey Sans", "H\u{2019}s H\u{2019}"), ['\u{2019}']);
        assert!(font_lacks("Hershey Sans", "Mom's Caf\u{e9}").is_empty());
        assert!(font_lacks("No Such Font Anywhere", "\u{2605}").is_empty());
        // Still a single-line font's lines, the H and the s as they are
        // without the apostrophe between them.
        let with = text_in("Hershey Sans", "fill", "H\u{2019}s");
        let Geometry::Stroke { lines, .. } = &with[0].geometry else {
            panic!("set in another font: {:?}", with[0].geometry);
        };
        let Geometry::Stroke { lines: plain, .. } = &text_in("Hershey Sans", "fill", "Hs")[0].geometry
        else {
            unreachable!()
        };
        assert!(lines.len() >= plain.len(), "{} vs {}", lines.len(), plain.len());
        assert_eq!(lines[..3], plain[..3], "the H is Hershey's");
        // An ordinary font keeps its own letters too.
        let star = text_in("Bebas Neue", "fill", "H\u{2605}");
        let h = text_in("Bebas Neue", "fill", "H");
        let (Geometry::Fill { rings: a, .. }, Geometry::Fill { rings: b, .. }) =
            (&star[0].geometry, &h[0].geometry)
        else {
            panic!("not outlines");
        };
        assert_eq!(a[0], b[0], "the H is Bebas Neue's");
        for font in ["EMS Tech", "EMS Allure", "Hershey Sans"] {
            for (text, size) in [(".", 21), (":", 11), ("i", 11)] {
                let svg = format!(
                    r##"<svg xmlns="http://www.w3.org/2000/svg" width="80mm" height="40mm" viewBox="0 0 80 40"><text id="fill" x="4" y="28" font-family="{font}" font-size="{size}" fill="#000000">{text}</text></svg>"##
                );
                let shapes = load(svg.as_bytes()).unwrap();
                let Geometry::Stroke { lines, .. } = &shapes[0].geometry else {
                    panic!("{font}: not lines");
                };
                let plain: Vec<Polyline> = lines.iter().map(|(l, _)| l.clone()).collect();
                let sewn = crate::stitch::stroke::joined(&plain, 5.0);
                assert_eq!(sewn.len(), lines.len(), "{font} {text:?}: a stroke was dropped");
                let d = crate::design::plan("t", &shapes, &crate::design::PlanOptions::default());
                assert!(d.stitch_count() >= 2 * lines.len(), "{font} {text:?}: {}", d.stitch_count());
            }
        }
    }

    /// Each letter of a single-line font in one piece of thread: its
    /// strokes touch or cross, and it goes back along one where they
    /// branch rather than cutting the thread.
    #[test]
    fn single_line_satin_lettering_is_a_narrow_column_along_each_stroke() {
        if std::env::var_os("ZIGZAG_FONT_DIR").is_some() {
            return;
        }
        for font in ["Hershey Sans", "EMS Readability", "Relief SingleLine"] {
            let shapes = text_in(font, "satin", "Text");
            assert!(shapes[0].is_single_line(), "{font}");
            let Geometry::Stroke { lines, .. } = &shapes[0].geometry else {
                unreachable!()
            };
            let d = crate::design::plan("t", &shapes, &crate::design::PlanOptions::default());
            assert!(d.stitch_count() > 20, "{font}");
            // Every needle point lies by a stroke: within the column's
            // half-width (0.4 mm) and the pull, never across from one
            // stroke to another (two strokes read as one satin's rails).
            let near = |p: P| {
                lines.iter().flat_map(|(l, _)| l.windows(2)).any(|w| {
                    let (a, b) = (w[0], w[1]);
                    let (dx, dy) = (b.x - a.x, b.y - a.y);
                    let len = dx * dx + dy * dy;
                    let t = if len > 0.0 {
                        (((p.x - a.x) * dx + (p.y - a.y) * dy) / len).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    p.dist(P::new(a.x + t * dx, a.y + t * dy)) < 8.0
                })
            };
            for b in &d.blocks {
                for r in &b.runs {
                    // (A jump's ends are on strokes; what's between is travel.)
                    let far = r.pts.iter().filter(|&&p| !near(p)).count();
                    assert!(far == 0, "{font}: {far} needle points off the strokes");
                }
            }
        }
    }

    #[test]
    fn single_line_letters_sew_without_trims() {
        if std::env::var_os("ZIGZAG_FONT_DIR").is_some() {
            return;
        }
        for (font, letters) in [
            ("Hershey Sans", "HAEKkxt4"),
            ("EMS Readability", "HAEkxt4"),
            ("Relief SingleLine", "HAExt4"),
        ] {
            for ch in letters.chars() {
                let shapes = text_in(font, "fill", &ch.to_string());
                let d = crate::design::plan("t", &shapes, &crate::design::PlanOptions::default());
                assert_eq!(d.trim_count(), 0, "{font} {ch}");
                assert!(d.stitch_count() > 5, "{font} {ch}");
            }
        }
    }

    /// Small script, whose strokes have points closer together than what
    /// counts as meeting: every stroke is still sewn, each word in the
    /// pieces it's written in.
    #[test]
    fn small_single_line_script_keeps_every_stroke() {
        if std::env::var_os("ZIGZAG_FONT_DIR").is_some() {
            return;
        }
        for (font, text, pieces) in [
            ("Hershey Script", "Mississippi", 5),
            ("Hershey Script", "Hello there", 2),
            ("EMS Allure", "Hello there", 2),
        ] {
            let svg = format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="80mm" height="40mm" viewBox="0 0 80 40"><text id="fill" x="4" y="28" font-family="{font}" font-size="6" fill="#000000">{text}</text></svg>"##
            );
            let shapes = load(svg.as_bytes()).unwrap();
            let Geometry::Stroke { lines, .. } = &shapes[0].geometry else {
                panic!("{font}: not lines");
            };
            let d = crate::design::plan("t", &shapes, &crate::design::PlanOptions::default());
            assert_eq!(d.trim_count() + 1, pieces, "{font} {text:?}");
            let plain: Vec<Polyline> = lines.iter().map(|(l, _)| l.clone()).collect();
            let sewn = crate::stitch::stroke::joined(&plain, 5.0);
            for w in plain.iter().flat_map(|l| l.windows(2)) {
                for k in 0..=4 {
                    let p = w[0] + (w[1] - w[0]) * (k as f64 / 4.0);
                    let off = sewn
                        .iter()
                        .flat_map(|l| l.windows(2))
                        .map(|s| {
                            let v = s[1] - s[0];
                            let l2 = v.dot(v);
                            let u = if l2 > 0.0 { ((p - s[0]).dot(v) / l2).clamp(0.0, 1.0) } else { 0.0 };
                            p.dist(s[0] + v * u)
                        })
                        .fold(f64::MAX, f64::min);
                    assert!(off <= 5.5, "{font} {text:?}: {:.2} mm not sewn", off / 10.0);
                }
            }
        }
    }

    #[test]
    fn font_lacks_cache_is_case_sensitive() {
        let db = fontdb();
        let Some(exact) = db
            .faces()
            .filter_map(|f| f.families.first().map(|(name, _)| name.clone()))
            .find(|name| name.to_lowercase() != *name)
        else {
            return;
        };
        let lower = exact.to_lowercase();
        let missing = "\u{1F9E0}";
        // Querying the wrong case first must not cache a None answer for the
        // exact-case family, and vice versa.
        let want_lower = db
            .query(&usvg::fontdb::Query {
                families: &[usvg::fontdb::Family::Name(&lower)],
                ..Default::default()
            })
            .is_some();
        let got_lower = font_lacks(&lower, missing);
        let got_exact = font_lacks(&exact, missing);
        let got_lower_again = font_lacks(&lower, missing);
        if !want_lower {
            assert!(got_lower.is_empty());
            assert!(got_lower_again.is_empty());
        }
        assert_eq!(got_exact, vec!['\u{1F9E0}']);
    }
}


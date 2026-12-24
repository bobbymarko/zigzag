//! Lettering objects: text typed in the studio, set in a system font, straight
//! or on an arc, and editable later. Stored as an ordinary SVG `<text>` (so
//! Illustrator shows real, editable text) with its settings in a
//! `data-tl-lettering` attribute.

pub mod thumbnail;

use super::{Document, xml_escape};
use crate::geom::{Affine, P, affine_inv, affine_mul};
use crate::params::Kind;
use crate::svg::{self, Geometry, PX_TO_UNITS};
use anyhow::{Context, Result, anyhow, bail};
use std::collections::{HashMap, HashSet};

/// Lettering settings by element id, each with the document revision and
/// the shape's color and stitch type they were read for. Shared by a
/// document's copies (undo steps), like its parsed tree.
pub(crate) type SpecMemo =
    std::sync::Arc<std::sync::Mutex<HashMap<String, (u64, [u8; 3], Kind, TextSpec)>>>;

/// Where the lines of a text object line up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Align {
    Left,
    #[default]
    Center,
    Right,
}

impl Align {
    pub fn name(self) -> &'static str {
        match self {
            Align::Left => "left",
            Align::Center => "center",
            Align::Right => "right",
        }
    }
    pub fn parse(s: &str) -> Option<Align> {
        match s {
            "left" | "start" => Some(Align::Left),
            "center" | "middle" => Some(Align::Center),
            "right" | "end" => Some(Align::Right),
            _ => None,
        }
    }
    fn anchor(self) -> &'static str {
        match self {
            Align::Left => "start",
            Align::Center => "middle",
            Align::Right => "end",
        }
    }
}

/// Letter case applied when the text is set (the typed text is kept).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Case {
    #[default]
    AsTyped,
    Upper,
    Lower,
    Title,
}

impl Case {
    pub fn name(self) -> &'static str {
        match self {
            Case::AsTyped => "as",
            Case::Upper => "upper",
            Case::Lower => "lower",
            Case::Title => "title",
        }
    }
    pub fn parse(s: &str) -> Option<Case> {
        match s {
            "as" | "typed" => Some(Case::AsTyped),
            "upper" => Some(Case::Upper),
            "lower" => Some(Case::Lower),
            "title" => Some(Case::Title),
            _ => None,
        }
    }
    pub fn apply(self, s: &str) -> String {
        match self {
            Case::AsTyped => s.to_string(),
            Case::Upper => s.to_uppercase(),
            Case::Lower => s.to_lowercase(),
            Case::Title => s
                .split(' ')
                .map(|w| {
                    let mut c = w.chars();
                    match c.next() {
                        Some(f) => {
                            f.to_uppercase().collect::<String>() + &c.as_str().to_lowercase()
                        }
                        None => String::new(),
                    }
                })
                .collect::<Vec<_>>()
                .join(" "),
        }
    }
}

/// On a text's baseline that's only part of its path: the whole of it.
const WHOLE_PATH: &str = "data-tl-path";

/// A text object's settings: Illustrator's Character and Paragraph panels,
/// the parts that matter for stitching, plus the baseline (straight, an
/// arc, or along a path you drew) and the stitch type.
#[derive(Clone, Debug, PartialEq)]
pub struct TextSpec {
    /// The text; newlines make lines.
    pub text: String,
    pub font: String,
    /// Height of capital letters, mm.
    pub size_mm: f64,
    /// Extra space between letters, mm (tracking).
    pub spacing_mm: f64,
    /// Baseline arc radius in mm: 0 = straight, > 0 arcs over the top (badge
    /// top), < 0 curves along the bottom.
    pub arc_mm: f64,
    pub bold: bool,
    pub italic: bool,
    pub color: [u8; 3],
    /// Stitch type for the letters.
    pub kind: Kind,
    /// Line spacing as a multiple of the cap height (1.5 ≈ normal).
    pub leading: f64,
    pub align: Align,
    /// Horizontal and vertical scale, percent.
    pub h_scale: f64,
    pub v_scale: f64,
    pub case: Case,
    /// Type on a path: the path (design units, relative to the text's
    /// origin) the baseline follows, instead of a line or arc.
    pub path: Option<crate::bezier::BezPath>,
    /// Where along the path the text starts, 0–1. (With no end of its own,
    /// it's where the text is aligned to, however it's aligned.)
    pub path_offset: f64,
    /// Where along the path the text's room ends, 0–1, if that's been set:
    /// it's aligned between the two, and what doesn't fit isn't drawn.
    /// Round a closed path it can be before the start, and at it is all
    /// the way round. (See [`Self::path_span`].)
    pub path_end: Option<f64>,
    /// Letters on the other side of the path (upside down, for the bottom
    /// of a circle).
    pub path_flip: bool,
    /// Pair kerning: (character index, mm) moves that character and the
    /// rest of its line by that much, so the gap before it changes.
    pub kern: Vec<(usize, f64)>,
    /// What kind of letters the font has, as last read from it (see
    /// [`svg::FontLike`]): kept, so a computer without the font sets the
    /// text in one like it.
    pub like: Option<svg::FontLike>,
    /// Link Letters: its letters sewn on from one to the next without a
    /// cut, by a jump or a run, where the thread goes no further than this
    /// (mm) between them; and each letter finished as near the next as it
    /// can be. A letter set to cut or not by hand (the Sequence panel's
    /// `letters`) is as it's set.
    pub link: Option<(crate::params::Link, f64)>,
}

/// A path's shape, to know it by wherever it is: places evenly along each
/// of its lines, from its center.
struct Outline {
    center: P,
    lines: Vec<(bool, Vec<P>)>,
}

impl Outline {
    /// How far apart two places can be and be the same one: 0.2 mm (a
    /// text's path is written in the SVG, rounded).
    const NEAR: f64 = 2.0;
    const STEPS: usize = 16;

    fn of(path: &crate::bezier::BezPath) -> Option<Outline> {
        let center = crate::bezier::bounds(path).center();
        let lines = path
            .iter()
            .map(|sp| {
                let m = crate::bezier::Measured::new(sp)?;
                let at = |k| m.at(k as f64 / Self::STEPS as f64).0 - center;
                Some((m.closed, (0..=Self::STEPS).map(at).collect()))
            })
            .collect::<Option<Vec<_>>>()?;
        (!lines.is_empty()).then_some(Outline { center, lines })
    }

    fn same(&self, other: &Outline) -> bool {
        self.lines.len() == other.lines.len()
            && self.lines.iter().zip(&other.lines).all(|((ac, a), (bc, b))| {
                ac == bc && a.iter().zip(b).all(|(p, q)| p.dist(*q) <= Self::NEAR)
            })
    }
}

impl Default for TextSpec {
    fn default() -> Self {
        TextSpec {
            text: "Text".into(),
            font: default_font(),
            size_mm: 8.0,
            spacing_mm: 0.4,
            arc_mm: 0.0,
            bold: true,
            italic: false,
            color: [30, 30, 30],
            kind: Kind::Satin,
            leading: 1.5,
            align: Align::Center,
            h_scale: 100.0,
            v_scale: 100.0,
            case: Case::AsTyped,
            path: None,
            path_offset: 0.0,
            path_end: None,
            path_flip: false,
            kern: Vec::new(),
            like: None,
            link: None,
        }
    }
}

impl TextSpec {
    /// What kind of letters the font has: read from it where it's here,
    /// else as it was where it was (see [`Self::like`]).
    pub fn font_like(&self) -> Option<svg::FontLike> {
        svg::font_like(&self.font).or(self.like)
    }

    /// The kerning before character `at`, mm.
    pub fn kern_at(&self, at: usize) -> f64 {
        self.kern
            .iter()
            .find(|(k, _)| *k == at)
            .map(|(_, v)| *v)
            .unwrap_or(0.0)
    }

    /// Set the kerning before character `at` (0 removes it).
    pub fn set_kern(&mut self, at: usize, mm: f64) {
        self.kern.retain(|(k, _)| *k != at);
        if mm.abs() >= 0.005 && at > 0 {
            self.kern.push((at, (mm * 100.0).round() / 100.0));
            self.kern.sort_by_key(|(k, _)| *k);
        }
    }

    /// Set the words to `text`, the kerning staying with the pairs of letters
    /// it was set for: those before what changed as they were, those after
    /// it moved along, and a pair that's no longer one without.
    pub fn retype(&mut self, text: &str) {
        let was: Vec<char> = self.text.chars().collect();
        let now: Vec<char> = text.chars().collect();
        let most = was.len().min(now.len());
        let before = (0..most).take_while(|&k| was[k] == now[k]).count();
        let after = (1..=most - before)
            .take_while(|&k| was[was.len() - k] == now[now.len() - k])
            .count();
        self.kern.retain_mut(|(k, _)| {
            if *k < before {
                return true;
            }
            // (Both its letters after what changed. Nothing changed: all are.)
            let follows = *k > was.len() - after || was == now;
            *k = (*k + now.len()).saturating_sub(was.len());
            follows
        });
        self.text = text.to_string();
    }

    /// SVG `dx`: one shift per character (the kerns), or nothing.
    fn dx_attr(&self) -> String {
        match self.dx_list(false) {
            list if list.is_empty() => String::new(),
            list => format!(" dx=\"{list}\""),
        }
    }

    /// The kerns as a `dx` list. A line's end isn't a character of the
    /// `<text>` (each line is a `<tspan>`), so it has no place in it.
    /// `breaks`: with one all the same, as up to 0.1.27 (see
    /// [`kerning_in_place`]).
    fn dx_list(&self, breaks: bool) -> String {
        if self.kern.is_empty() {
            return String::new();
        }
        let set = self.case.apply(&self.text);
        let n = set.chars().count();
        let last = self.kern.iter().map(|(k, _)| *k).max().unwrap_or(0).min(n);
        (0..=last)
            .zip(set.chars().map(Some).chain([None]))
            .filter(|(_, c)| breaks || !matches!(c, Some('\n' | '\r')))
            .map(|(k, _)| crate::params::fmt_num(self.kern_at(k)))
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// The text as set: case applied, lines split. (A carriage return,
    /// pasted in, is a line's end too, alone or before a line feed: XML
    /// reads one back as a line feed, whatever was meant by it.)
    pub fn lines(&self) -> Vec<String> {
        self.case
            .apply(&self.text)
            .replace("\r\n", "\n")
            .split(['\n', '\r'])
            .map(str::to_string)
            .collect()
    }
}

/// Font families available to lettering, sorted. (Not the ones a Mac or
/// an iPad keeps for its own interface, whose names start with a dot:
/// keyboard caps, clock numerals and the like. A design that names one is
/// still set in it.)
pub fn font_families() -> Vec<String> {
    static CACHE: std::sync::Mutex<Option<(usize, Vec<String>)>> = std::sync::Mutex::new(None);
    let faces = svg::font_faces();
    if let Some((n, ref v)) = *CACHE.lock().unwrap_or_else(|e| e.into_inner())
        && n == faces
    {
        return v.clone();
    }
    let db = svg::fontdb();
    let mut v: Vec<String> = db
        .faces()
        .flat_map(|f| f.families.first().map(|(n, _)| n.clone()))
        .filter(|n| !n.starts_with('.'))
        // (And BX fonts: see `formats::bx`.)
        .chain(crate::formats::bx::names())
        .collect();
    v.sort_by_cached_key(|s| s.to_lowercase());
    v.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    *CACHE.lock().unwrap_or_else(|e| e.into_inner()) = Some((faces, v.clone()));
    v
}

/// A clean sans font for embroidery lettering, whatever's installed.
pub fn default_font() -> String {
    static CACHE: std::sync::Mutex<Option<(usize, String)>> = std::sync::Mutex::new(None);
    let faces = svg::font_faces();
    if let Some((n, ref f)) = *CACHE.lock().unwrap_or_else(|e| e.into_inner())
        && n == faces
    {
        return f.clone();
    }
    let fams = font_families();
    let chosen = [
        "Poppins",
        "Inter",
        "Arial",
        "Helvetica",
        "Liberation Sans",
        "DejaVu Sans",
        "FreeSans",
    ]
    .into_iter()
    .find_map(|want| {
        fams.iter()
            .find(|f| f.eq_ignore_ascii_case(want))
            .cloned()
    })
    .or_else(|| fams.into_iter().next())
    .unwrap_or_else(|| "sans-serif".into());
    *CACHE.lock().unwrap_or_else(|e| e.into_inner()) = Some((faces, chosen.clone()));
    chosen
}

fn quote_css_family(name: &str, force: bool) -> String {
    let generic = matches!(
        name.to_ascii_lowercase().as_str(),
        "serif"
            | "sans-serif"
            | "monospace"
            | "cursive"
            | "fantasy"
            | "system-ui"
            | "emoji"
            | "math"
            | "fangsong"
    );
    // (Every other name is quoted: an unquoted CSS family name is a list of
    // identifiers, so one with a token that starts with a digit — BX fonts
    // such as "Rivermill Shelley 2 Inch" — fails to parse and usvg drops the
    // whole declaration, setting the text in its default font instead.)
    if generic && !force {
        return name.to_string();
    }
    if name.contains('\'') && !name.contains('"') {
        format!("\"{name}\"")
    } else {
        format!("'{}'", name.replace('\\', "\\\\").replace('\'', "\\'"))
    }
}

/// `xml` with its lettering's font names quoted where they were written
/// without: up to 0.1.27 a name with a word that starts with a digit
/// ("Rivermill Shelley 2 Inch") was, and the text was drawn in the default
/// font (see [`quote_css_family`]). None where there are none.
pub(super) fn families_quoted(xml: &str) -> Option<String> {
    const ATTR: &str = "font-family=\"";
    // (Such a name was written whole and on its own. One that reads as it
    // is stays as it was written.)
    let unread = |family: &str| {
        !family.contains(['\'', '"', ',', '\\'])
            && family.split_whitespace().any(|word| {
                let word = word.strip_prefix('-').unwrap_or(word);
                word.starts_with(|c: char| c.is_ascii() && !c.is_ascii_alphabetic() && c != '_')
                    || word.contains(|c: char| c.is_ascii() && !c.is_ascii_alphanumeric() && !matches!(c, '-' | '_'))
            })
    };
    // (Looked for in the text first: most files have none, and needn't be
    // parsed once more to know it.)
    if !xml.contains("data-tl-lettering")
        || !xml.split(ATTR).skip(1).any(|rest| rest.split('"').next().is_some_and(unread))
    {
        return None;
    }
    let doc = svg::parse_xml(xml).ok()?;
    let edits: Vec<_> = doc
        .descendants()
        .filter(|n| n.has_attribute("data-tl-lettering"))
        .filter_map(|n| n.attribute_node("font-family"))
        .filter(|a| unread(a.value()))
        .map(|a| (a.range_value(), xml_escape(&quote_css_family(a.value().trim(), true)).replace("&apos;", "'")))
        .collect();
    (!edits.is_empty()).then(|| super::apply_edits(xml, edits))
}

/// `xml` with the kerning of its lettering's later lines where it was set.
/// Up to 0.1.27 each line's end had a place in the `dx` list, though it's
/// no character of the text: the kerns after one came a letter late, and
/// the last were lost. None where there are none. (Only a list that's just
/// what was written then is changed.)
pub(super) fn kerning_in_place(xml: &str) -> Option<String> {
    if !xml.contains("data-tl-lettering") || !xml.contains(" dx=\"") || !xml.contains("kern=") {
        return None;
    }
    let doc = svg::parse_xml(xml).ok()?;
    let edits: Vec<_> = doc
        .descendants()
        .filter(|n| n.tag_name().name() == "text")
        .filter_map(|n| {
            let (data, dx) = (n.attribute("data-tl-lettering")?, n.attribute_node("dx")?);
            let spec = TextSpec::parse_data(data, set_text(n), [0; 3], Kind::Fill);
            let now = spec.dx_list(false);
            (dx.value() == spec.dx_list(true) && dx.value() != now).then(|| (dx.range_value(), now))
        })
        .collect();
    (!edits.is_empty()).then(|| super::apply_edits(xml, edits))
}

fn font_attrs(spec: &TextSpec) -> String {
    // The font, then others like it for a computer that hasn't got it
    // (as CSS does it): the text is still in the font where it's here.
    let family = match spec.font_like() {
        Some(like) => format!("{}, {}", quote_css_family(&spec.font, true), like.fallbacks()),
        None => quote_css_family(&spec.font, false),
    };
    format!(
        "font-family=\"{}\" font-weight=\"{}\" font-style=\"{}\"",
        // (In double quotes here, so its own can stay as they're usually
        // written.)
        xml_escape(&family).replace("&apos;", "'"),
        if spec.bold { "bold" } else { "normal" },
        if spec.italic { "italic" } else { "normal" }
    )
}

/// Cap height ÷ font size for this font (measured from an "H"). A BX
/// font's size is its capitals' height (see `bx::lay_out`).
fn cap_ratio(spec: &TextSpec) -> f64 {
    if crate::formats::bx::is_stitch_font(&spec.font) {
        return 1.0;
    }
    type Ratios = HashMap<(String, bool, bool, usize), f64>;
    static CACHE: std::sync::Mutex<Option<Ratios>> = std::sync::Mutex::new(None);
    // (With the number of faces there are: a font that wasn't there when
    // it was asked for was measured in a stand-in, and is measured again
    // once it's added.)
    let key = (spec.font.clone(), spec.bold, spec.italic, svg::font_faces());
    if let Some(v) = CACHE
        .lock()
        .unwrap()
        .get_or_insert_with(HashMap::new)
        .get(&key)
    {
        return *v;
    }
    let probe = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="200"><text x="10" y="150" font-size="100" {}>H</text></svg>"#,
        font_attrs(spec)
    );
    let ratio = svg::load(probe.as_bytes())
        .ok()
        .map(|shapes| svg::shapes_bounds(&shapes).height() / PX_TO_UNITS / 100.0)
        .filter(|r| *r > 0.2 && *r < 1.2)
        .unwrap_or(0.7);
    CACHE
        .lock()
        .unwrap()
        .get_or_insert_with(HashMap::new)
        .insert(key, ratio);
    ratio
}

/// Id token holding a text's settings (font, size, spacing, arc…), and the
/// one holding the text itself. Written into the id next to the stitch
/// settings so text survives Illustrator, which keeps ids (as layer names)
/// but drops `data-` attributes: as live type, or as outlines that can be
/// turned back into text.
const TYPE_KEY: &str = "type=";
const TEXT_KEY: &str = "txt=";

/// Percent-encode all but ASCII letters, digits, `.` and `-`, so a value is
/// a single token in an id (ids split on spaces, `_`, `,` and `;`).
fn pct(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b == b'.' || b == b'-' {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn unpct(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && let Some(v) = s
                .get(i + 1..i + 3)
                .and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The `type=` and `txt=` tokens in an id (Illustrator's `_xHH_` escapes
/// undone), as found.
pub fn type_tokens(id: &str) -> Vec<String> {
    crate::params::decode_illustrator_id(id)
        .split([' ', '_', ',', ';'])
        .filter(|t| t.starts_with(TYPE_KEY) || t.starts_with(TEXT_KEY))
        .map(str::to_string)
        .collect()
}

/// True if the id records text (its settings and its characters).
pub fn has_type_tokens(id: &str) -> bool {
    let t = type_tokens(id);
    t.iter().any(|t| t.starts_with(TYPE_KEY)) && t.iter().any(|t| t.starts_with(TEXT_KEY))
}

impl TextSpec {
    /// The tokens that record this text in an id (see [`TYPE_KEY`]). A
    /// baseline path goes in too (mm), since there's no sibling path to
    /// read it from once Illustrator has had the file.
    pub(crate) fn id_tokens(&self) -> Vec<String> {
        let mut data = self.data_attr();
        if let Some(path) = &self.path {
            let mm = crate::bezier::transform(path, [0.1, 0.0, 0.0, 0.1, 0.0, 0.0]);
            data.push_str(";path=");
            data.push_str(&crate::bezier::to_svg_d(&mm));
        }
        vec![
            format!("{TYPE_KEY}{}", pct(&data)),
            format!("{TEXT_KEY}{}", pct(&self.text)),
        ]
    }

    /// Text recorded in an id by [`Self::id_tokens`], if any.
    pub fn from_id(id: &str, color: [u8; 3], kind: Kind) -> Option<TextSpec> {
        let toks = type_tokens(id);
        let data = toks
            .iter()
            .find_map(|t| t.strip_prefix(TYPE_KEY))
            .map(unpct)?;
        let text = toks
            .iter()
            .find_map(|t| t.strip_prefix(TEXT_KEY))
            .map(unpct)?;
        if text.trim().is_empty() {
            return None;
        }
        let mut spec = TextSpec::parse_data(&data, text, color, kind);
        if data.contains("onpath=1")
            && let Some(d) = data.split(';').find_map(|kv| kv.strip_prefix("path="))
        {
            let p = crate::bezier::from_svg_d(d);
            spec.path = Some(crate::bezier::transform(
                &p,
                [10.0, 0.0, 0.0, 10.0, 0.0, 0.0],
            ));
        }
        Some(spec)
    }

    fn data_attr(&self) -> String {
        let n = crate::params::fmt_num;
        let mut s = format!(
            "font={};size={};spacing={};arc={};bold={};italic={}",
            self.font.replace(';', ","),
            n(self.size_mm),
            n(self.spacing_mm),
            n(self.arc_mm),
            self.bold as u8,
            self.italic as u8
        );
        if self.leading != 1.5 {
            s.push_str(&format!(";leading={}", n(self.leading)));
        }
        if self.align != Align::Center {
            s.push_str(&format!(";align={}", self.align.name()));
        }
        if self.h_scale != 100.0 {
            s.push_str(&format!(";hscale={}", n(self.h_scale)));
        }
        if self.v_scale != 100.0 {
            s.push_str(&format!(";vscale={}", n(self.v_scale)));
        }
        if self.case != Case::AsTyped {
            s.push_str(&format!(";case={}", self.case.name()));
        }
        if self.path.is_some() {
            s.push_str(&format!(
                ";onpath=1;offset={};flip={}",
                n(self.path_offset),
                self.path_flip as u8
            ));
            if let Some(end) = self.path_end {
                s.push_str(&format!(";end={}", n(end)));
            }
        }
        if let Some(like) = self.font_like() {
            s.push_str(";like=");
            s.push_str(like.name());
        }
        if let Some(link) = self.link {
            s.push_str(";link=");
            s.push_str(&crate::params::Link::link_code(link));
        }
        if !self.kern.is_empty() {
            s.push_str(";kern=");
            s.push_str(
                &self
                    .kern
                    .iter()
                    .map(|(k, v)| format!("{k}:{}", n(*v)))
                    .collect::<Vec<_>>()
                    .join(","),
            );
        }
        s
    }

    fn parse_data(v: &str, text: String, color: [u8; 3], kind: Kind) -> TextSpec {
        let mut s = TextSpec {
            text,
            font: String::new(),
            size_mm: 8.0,
            spacing_mm: 0.4,
            arc_mm: 0.0,
            bold: true,
            italic: false,
            color,
            kind,
            leading: 1.5,
            align: Align::Center,
            h_scale: 100.0,
            v_scale: 100.0,
            case: Case::AsTyped,
            path: None,
            path_offset: 0.0,
            path_end: None,
            path_flip: false,
            kern: Vec::new(),
            like: None,
            link: None,
        };
        let mut has_font = false;
        for kv in v.split(';') {
            let Some((k, v)) = kv.split_once('=') else {
                continue;
            };
            let num = v.parse::<f64>().ok().filter(|n| n.is_finite());
            match k {
                "font" => {
                    s.font = v.to_string();
                    has_font = true;
                }
                "size" => s.size_mm = num.unwrap_or(s.size_mm).max(1.0),
                "spacing" => s.spacing_mm = num.unwrap_or(0.0),
                "arc" => s.arc_mm = num.unwrap_or(0.0),
                "bold" => s.bold = v == "1",
                "italic" => s.italic = v == "1",
                "leading" => s.leading = num.unwrap_or(1.5).clamp(0.5, 5.0),
                "align" => s.align = Align::parse(v).unwrap_or_default(),
                "hscale" => s.h_scale = num.unwrap_or(100.0).clamp(20.0, 400.0),
                "vscale" => s.v_scale = num.unwrap_or(100.0).clamp(20.0, 400.0),
                "case" => s.case = Case::parse(v).unwrap_or_default(),
                "offset" => s.path_offset = num.unwrap_or(0.0).clamp(0.0, 1.0),
                "end" => s.path_end = num.map(|n| n.clamp(0.0, 1.0)),
                "flip" => s.path_flip = v == "1",
                "like" => s.like = svg::FontLike::parse(v),
                "link" => s.link = crate::params::Link::parse_link(v),
                "kern" => {
                    s.kern = v
                        .split(',')
                        .filter_map(|kv| {
                            let (k, v) = kv.split_once(':')?;
                            Some((k.parse().ok()?, v.parse::<f64>().ok()?))
                        })
                        .collect();
                }
                _ => {}
            }
        }
        if !has_font {
            s.font = default_font();
        }
        s
    }

    /// The path as the letters go along it (the other way when they're
    /// flipped), by how far along it things are. Only of one line: text
    /// on a path of several has no one start and end.
    pub fn measured_path(&self) -> Option<crate::bezier::Measured> {
        let [sp] = self.path.as_deref()? else {
            return None;
        };
        if self.path_flip {
            crate::bezier::Measured::new(&crate::bezier::reversed(sp))
        } else {
            crate::bezier::Measured::new(sp)
        }
    }

    /// From where to where along its path ([`Self::measured_path`], whose
    /// `closed` this is) the text has its room. Round a closed path the end
    /// can be past 1. (After VectorCraft's `TextKind::path_span`.)
    pub fn path_span(&self, closed: bool) -> (f64, f64) {
        let s = self.path_offset.clamp(0.0, 1.0);
        match (self.path_end, self.align) {
            (Some(e), _) if closed => {
                let run = (e - s).rem_euclid(1.0);
                (s, s + if !(1e-6..=1.0 - 1e-6).contains(&run) { 1.0 } else { run })
            }
            (Some(e), _) => (s, e.clamp(s, 1.0)),
            (None, Align::Left) => (s, 1.0),
            // (As much of it as is the same on either side.)
            (None, Align::Center) => (s - s.min(1.0 - s), s + s.min(1.0 - s)),
            (None, Align::Right) => (0.0, s),
        }
    }

    /// Give the text its room along its path, as [`Self::path_span`] says
    /// it.
    pub fn set_path_span(&mut self, (s, e): (f64, f64), closed: bool) {
        let within = |f: f64| if closed { f.rem_euclid(1.0) } else { f.clamp(0.0, 1.0) };
        self.path_offset = within(s);
        self.path_end = Some(if e - s >= 1.0 - 1e-6 && closed { within(s) } else { within(e) });
    }

    /// Put the letters on the other side of the path, where they are.
    pub fn flip_path(&mut self) {
        if let Some(m) = self.measured_path() {
            let (s, e) = self.path_span(m.closed);
            let start = m.from_other_end(e);
            self.set_path_span((start, start + (e - s)), m.closed);
        }
        self.path_flip = !self.path_flip;
    }

    /// The scale the glyphs are drawn at, if not 1: h_scale and v_scale as
    /// factors. (Text on a path isn't scaled: it would leave the path.)
    fn glyph_scale(&self) -> Option<(f64, f64)> {
        (self.path.is_none() && (self.h_scale != 100.0 || self.v_scale != 100.0))
            .then_some((self.h_scale / 100.0, self.v_scale / 100.0))
    }

    /// The `<text>` element (plus its baseline path, if any), in mm around
    /// the origin.
    fn element(&self, id: &str, arc_id: &str, transform: Option<&str>) -> String {
        let n = crate::params::fmt_num;
        let font_size = self.size_mm / cap_ratio(self);
        let fill = format!(
            "#{:02x}{:02x}{:02x}",
            self.color[0], self.color[1], self.color[2]
        );
        // Horizontal and vertical scale: the glyphs scaled about the origin,
        // innermost in the element's one transform (after where it's been
        // put: `transform`, which [`Document::set_lettering`] hands back
        // without the scale that was in it).
        let t = match (transform, self.glyph_scale()) {
            (None, None) => String::new(),
            (t, scale) => format!(
                " transform=\"{}\"",
                [
                    t.map(xml_escape),
                    scale.map(|(h, v)| format!("scale({} {})", n(h), n(v)))
                ]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" ")
            ),
        };
        let common = format!(
            "id=\"{}\"{t} xml:space=\"preserve\" data-tl-lettering=\"{}\" {} font-size=\"{}\" letter-spacing=\"{}\"{} fill=\"{fill}\" text-anchor=\"{}\"",
            xml_escape(id),
            xml_escape(&self.data_attr()),
            font_attrs(self),
            n(font_size),
            n(self.spacing_mm),
            self.dx_attr(),
            self.align.anchor(),
        );
        let lines = self.lines();
        let body = |s: &str| xml_escape(s);
        // Along a path, `x` is a distance along it: where the line is moved
        // to for the spaces at its end (see `trailing_shift`).
        let along = |line: &str| {
            let x = self.trailing_shift(line, font_size);
            if x == 0.0 { String::new() } else { format!(" x=\"{}\"", n(x)) }
        };
        if let Some(path) = &self.path {
            // Type on a path: the baseline is the path (in mm, which is
            // 1/10 of design units), reversed to put the letters on its
            // other side. Lines beyond the first are ignored.
            let mut p = path.clone();
            if self.path_flip {
                p = p.iter().map(crate::bezier::reversed).collect();
            }
            let mm = [0.1, 0.0, 0.0, 0.1, 0.0, 0.0];
            let d = crate::bezier::to_svg_d(&crate::bezier::transform(&p, mm));
            let text = lines.first().cloned().unwrap_or_default();
            // With an end of its own, its baseline is only the part of the
            // path that's its room: the letters are aligned in that, none
            // are drawn past its ends, and round a closed path they go on
            // over its start. The whole path's beside it.
            let room = self.path_end.and_then(|_| {
                let m = self.measured_path()?;
                let (s, e) = self.path_span(m.closed);
                m.part(s, e)
            });
            if let Some(room) = room {
                let room = crate::bezier::to_svg_d(&crate::bezier::transform(&vec![room], mm));
                let offset = match self.align {
                    Align::Left => 0,
                    Align::Center => 50,
                    Align::Right => 100,
                };
                return format!(
                    "<path id=\"{arc_id}\" d=\"{room}\" {WHOLE_PATH}=\"{d}\" fill=\"none\" stroke=\"none\"/><text {common}{}><textPath href=\"#{arc_id}\" startOffset=\"{offset}%\">{}</textPath></text>",
                    along(&text),
                    body(&text)
                );
            }
            let offset = match self.align {
                Align::Left => self.path_offset * 100.0,
                Align::Center => 50.0 + (self.path_offset - 0.5) * 100.0,
                Align::Right => 100.0 - (1.0 - self.path_offset) * 100.0,
            };
            return format!(
                "<path id=\"{arc_id}\" d=\"{d}\" fill=\"none\" stroke=\"none\"/><text {common}{}><textPath href=\"#{arc_id}\" startOffset=\"{}%\">{}</textPath></text>",
                along(&text),
                n(offset.clamp(0.0, 100.0)),
                body(&text)
            );
        }
        if self.arc_mm.abs() < 0.5 {
            // Lines stacked `leading` cap heights apart, the block centered
            // on the origin; each line's caps sit on its baseline.
            let step = self.size_mm * self.leading;
            let total = step * (lines.len().saturating_sub(1)) as f64;
            let spans: String = lines
                .iter()
                .enumerate()
                .map(|(k, l)| {
                    let y = self.size_mm / 2.0 - total / 2.0 + k as f64 * step;
                    let x = self.trailing_shift(l, font_size);
                    format!("<tspan x=\"{}\" y=\"{}\">{}</tspan>", n(x), n(y), body(l))
                })
                .collect();
            return format!("<text {common}>{spans}</text>");
        }
        let r = self.arc_mm.abs();
        let d = if self.arc_mm > 0.0 {
            // Over the top: circle center below, letters standing on the arc.
            format!("M {} {r} A {r} {r} 0 0 1 {r} {r}", -r)
        } else {
            // Along the bottom: circle center above, letters inside it.
            format!("M {} {} A {r} {r} 0 0 0 {r} {}", -r, -r, -r)
        };
        let text = lines.first().cloned().unwrap_or_default();
        let offset = match self.align {
            Align::Left => 0.0,
            Align::Center => 50.0,
            Align::Right => 100.0,
        };
        format!(
            "<path id=\"{arc_id}\" d=\"{d}\" fill=\"none\" stroke=\"none\"/><text {common}{}><textPath href=\"#{arc_id}\" startOffset=\"{}%\">{}</textPath></text>",
            along(&text),
            n(offset),
            body(&text)
        )
    }

    /// How far along its baseline a line is moved so that its letters stay
    /// where its alignment puts them. The spaces at a line's end are kept,
    /// and are part of the width its anchor measures: left alone, they'd
    /// push the letters aside as they're typed (by half their width when
    /// centered, by all of it when right-aligned).
    fn trailing_shift(&self, line: &str, font_size: f64) -> f64 {
        let part = match self.align {
            Align::Left => return 0.0,
            Align::Center => 0.5,
            Align::Right => 1.0,
        };
        let letters = line.trim_end_matches(LAID_OUT_AS_SPACES);
        let spaces = line[letters.len()..].chars().count();
        // (A line of nothing but spaces has no letters to keep in place.)
        if spaces == 0 || letters.is_empty() {
            return 0.0;
        }
        spaces as f64 * self.space_advance(font_size) * part
    }

    /// From one space to the next, mm, in this font at this size and
    /// tracking: as the layout sets two of them between letters. Measured
    /// once for each font, size and tracking (typing asks at every key).
    fn space_advance(&self, font_size: f64) -> f64 {
        // (A BX font's space is a share of its size: see `bx::lay_out`.)
        if crate::formats::bx::is_stitch_font(&self.font) {
            return crate::formats::bx::SPACE * font_size + self.spacing_mm;
        }
        type Measured = (usize, HashMap<String, f64>);
        static CACHE: std::sync::Mutex<Option<Measured>> = std::sync::Mutex::new(None);
        let sample = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"200\" height=\"200\"><text id=\"sample\" xml:space=\"preserve\" {} font-size=\"{}\" letter-spacing=\"{}\">H  H</text></svg>",
            font_attrs(self),
            crate::params::fmt_num(font_size),
            crate::params::fmt_num(self.spacing_mm),
        );
        // (Fonts come and go, and a name may mean another font then.)
        let faces = svg::font_faces();
        if let Some((n, known)) = &*CACHE.lock().unwrap_or_else(|e| e.into_inner())
            && *n == faces
            && let Some(v) = known.get(&sample)
        {
            return *v;
        }
        let measured = (|| {
            let tree = svg::parse_tree(sample.as_bytes()).ok()?;
            let usvg::Node::Text(text) = tree.node_by_id("sample")? else {
                return None;
            };
            let mut spaces = text
                .layouted()
                .iter()
                .flat_map(|span| &span.positioned_glyphs)
                .filter(|g| g.text == " ");
            let (a, b) = (spaces.next()?, spaces.next()?);
            Some(f64::from(b.transform().tx - a.transform().tx))
        })();
        // (Not measured, the font not being here say: the line isn't
        // moved, and it's asked again next time.)
        let Some(v) = measured else {
            return 0.0;
        };
        let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if !matches!(&*cache, Some((n, _)) if *n == faces) {
            *cache = Some((faces, HashMap::new()));
        }
        if let Some((_, known)) = &mut *cache {
            known.insert(sample, v);
        }
        v
    }
}

/// What the layout sets as a space when spaces are kept: the space itself,
/// and a tab (pasted in).
pub(super) const LAID_OUT_AS_SPACES: [char; 2] = [' ', '\t'];

/// The lines of text read from an element that doesn't keep its spaces
/// (`xml:space` isn't `preserve`: all lettering from before spaces were
/// kept), as they're drawn: a tab or a line end is a space, a run of spaces
/// is one, and none start the first line or end the last. `lines` are its
/// text nodes' (one tspan each). This is usvg's `trim_text_nodes`, which is
/// what lays such text out, so the text read is the glyphs there are, one
/// for one, and setting it again with its spaces kept draws the same.
fn as_drawn(lines: &mut [String]) {
    for l in lines.iter_mut() {
        let mut out = String::with_capacity(l.len());
        for c in l.chars() {
            let c = if matches!(c, '\r' | '\n' | '\t') { ' ' } else { c };
            if c == ' ' && out.ends_with(' ') {
                continue;
            }
            out.push(c);
        }
        *l = out;
    }
    // (An empty tspan has no text node.)
    let nodes: Vec<usize> = (0..lines.len()).filter(|&k| !lines[k].is_empty()).collect();
    if let [only] = nodes[..] {
        let t = &mut lines[only];
        if t == " " {
            t.clear();
            return;
        }
        if t.ends_with(' ') {
            t.pop();
        }
        if t.starts_with(' ') {
            t.remove(0);
        }
        return;
    }
    // Pair by pair, as one text: a space ending one node and another
    // starting the next are one space.
    let pairs = nodes.len().saturating_sub(1);
    let mut last_with_letters: Option<usize> = None;
    for i in 0..pairs {
        let (mut a, b) = (nodes[i], nodes[i + 1]);
        if lines[a].is_empty()
            && let Some(n) = last_with_letters
        {
            a = n;
        }
        let (a_starts, a_ends) = (lines[a].starts_with(' '), lines[a].ends_with(' '));
        let (b_starts, b_ends) = (lines[b].starts_with(' '), lines[b].ends_with(' '));
        if a_ends && b_starts {
            lines[a].pop();
        }
        let (first, last) = (i == 0, i + 1 == pairs);
        if first && a_starts && !lines[a].is_empty() {
            lines[a].remove(0);
        } else if last && b_ends && !lines[b].is_empty() {
            lines[b].pop();
        }
        if last && a_ends && lines[b].is_empty() && lines[a].ends_with(' ') {
            lines[a].pop();
        }
        if !lines[a].trim().is_empty() {
            last_with_letters = Some(a);
        }
    }
}

impl Document {
    /// mm around the hoop center → this document's root user units.
    pub(super) fn mm_to_user(&self) -> Result<Affine> {
        let r_inv = affine_inv(self.root_transform()?)
            .ok_or_else(|| anyhow!("document root transform isn't invertible"))?;
        let k = 10.0 / PX_TO_UNITS;
        Ok(affine_mul(
            r_inv,
            [
                k,
                0.0,
                0.0,
                k,
                self.offset.x / PX_TO_UNITS,
                self.offset.y / PX_TO_UNITS,
            ],
        ))
    }

    /// Add lettering centered at `center_mm`. Returns the new shape's index.
    pub fn add_lettering(&mut self, spec: &TextSpec, center_mm: (f64, f64)) -> Result<usize> {
        self.add_lettering_named(spec, center_mm, None)
    }

    /// [`Self::add_lettering`] with the element's id (name) chosen, made
    /// unique if it's taken.
    fn add_lettering_named(
        &mut self,
        spec: &TextSpec,
        center_mm: (f64, f64),
        name: Option<&str>,
    ) -> Result<usize> {
        let i = self.set_new_lettering(spec, crate::geom::translation(P::new(center_mm.0, center_mm.1)), name)?;
        // Arcs hang off their baseline: center the letters themselves on the
        // point asked for. Text on a path stays put: the point is the
        // path's center, which the baseline is relative to.
        let b = svg::shapes_bounds(&self.shapes[i..=i]);
        let shift = P::new(center_mm.0 * 10.0, center_mm.1 * 10.0) - b.center();
        if shift.len() > 1.0 && spec.path.is_none() {
            let uid = self.shapes[i].uid;
            self.transform(&[i], crate::geom::translation(shift))?;
            return self
                .shapes
                .iter()
                .position(|s| s.uid == uid)
                .ok_or_else(|| anyhow!("lettering vanished"));
        }
        Ok(i)
    }

    /// Add lettering where `place` (in mm) puts it, set around the middle of
    /// the hoop: its baseline and not its letters' middle, so nothing moves
    /// with the letters it has. Returns the new shape's index.
    pub(super) fn add_lettering_as_set(&mut self, spec: &TextSpec, place: Affine) -> Result<usize> {
        self.set_new_lettering(spec, place, None)
    }

    fn set_new_lettering(&mut self, spec: &TextSpec, place: Affine, name: Option<&str>) -> Result<usize> {
        if spec.text.trim().is_empty() {
            bail!("type some text first");
        }
        self.sync()?;
        let m = affine_mul(self.mm_to_user()?, place);
        let words: Vec<String> = spec
            .text
            .split_whitespace()
            .take(3)
            .map(|w| {
                w.chars()
                    .filter(|c| c.is_alphanumeric())
                    .collect::<String>()
            })
            .filter(|w| !w.is_empty())
            .collect();
        let mut id = match name {
            Some(given) => given.to_string(),
            None => format!(
                "text_{}",
                if words.is_empty() {
                    "lettering".into()
                } else {
                    words.join("_")
                }
            ),
        };
        let used: HashSet<String> = {
            let doc = crate::svg::parse_xml(&self.xml).context("parsing document")?;
            doc.descendants()
                .filter_map(|n| n.attribute("id").map(str::to_string))
                .collect()
        };
        let base = id.clone();
        let mut k = 2;
        while used.contains(&id) {
            id = format!("{base}_#{k}");
            k += 1;
        }
        // A group number not in the file yet (it may hold ZigZag groups
        // from an earlier session, or ones that came back from Illustrator).
        self.next_group += 1;
        while used.contains(&format!("tl-lettering-{}", self.next_group))
            || used.contains(&format!("tl-arc-{}", self.next_group))
        {
            self.next_group += 1;
        }
        let n = self.next_group;
        let el = spec.element(&id, &format!("tl-arc-{n}"), None);
        let group = format!(
            "<g id=\"tl-lettering-{n}\" transform=\"matrix({} {} {} {} {} {})\">{el}</g>\n",
            m[0], m[1], m[2], m[3], m[4], m[5]
        );
        super::insert_before_root_close(&mut self.xml, &group)?;
        let map = self.uid_map(&HashMap::new());
        self.import(&map)?;
        let i = self
            .shapes
            .iter()
            .position(|s| s.id == id)
            .ok_or_else(|| anyhow!("the font produced no outlines for that text"))?;
        self.shapes[i].params.kind = Some(spec.kind);
        Ok(i)
    }

    /// The lettering settings of shape `index`, if it's a lettering object.
    /// Whether object `index` is lettering (editable text). Cheap: no
    /// parse.
    pub fn is_lettering(&self, index: usize) -> bool {
        self.shapes.get(index).is_some_and(|s| self.lettering_ids.contains(&s.id))
    }

    pub fn lettering(&self, index: usize) -> Option<TextSpec> {
        self.lettering_at(index, None)
    }

    /// The objects left over from putting the texts among `going` on
    /// them, to go with those: once no other text is on it, a path that's
    /// still not sewn is nothing but its text's. (VectorCraft and
    /// Illustrator put the path itself in the text. Here it's an object
    /// still, so two texts can share one, or it can be sewn again.)
    ///
    /// The text has a path of its own, as it was drawn, which is what the
    /// object's known by: ids change with what's set on it. That's the one
    /// object that's that shape, in its place or (the text having been
    /// moved) in the whole design. Where it could be another, none.
    pub fn paths_left_by(&self, going: &[usize]) -> Vec<usize> {
        let on_path = |i: usize| self.lettering(i).and_then(|t| t.path).filter(|p| !p.is_empty());
        let texts: Vec<(usize, Outline)> = going
            .iter()
            .filter(|&&i| self.is_lettering(i))
            .filter_map(|&i| Some((i, Outline::of(&on_path(i)?)?)))
            .collect();
        if texts.is_empty() {
            return Vec::new();
        }
        let staying: Vec<Outline> = (0..self.shapes.len())
            .filter(|i| self.is_lettering(*i) && !going.contains(i))
            .filter_map(|i| Outline::of(&on_path(i)?))
            .collect();
        // (An object once, by its shape: its outline's the same path.)
        let objects: Vec<(usize, Outline)> = self
            .all_edit_paths()
            .iter()
            .enumerate()
            .filter(|&(i, _)| !self.is_lettering(i) && !going.contains(&i))
            .filter(|&(i, _)| self.shapes[..i].iter().all(|s| s.id != self.shapes[i].id))
            .filter_map(|(i, p)| Some((i, Outline::of(p.as_ref()?)?)))
            .collect();
        let mut out = Vec::new();
        for (i, text) in &texts {
            if staying.iter().any(|t| t.same(text)) {
                continue;
            }
            let like: Vec<&(usize, Outline)> =
                objects.iter().filter(|(_, o)| o.same(text)).collect();
            let place = self
                .text_frame(*i)
                .map(|m| crate::geom::affine_apply(m, text.center));
            let here: Vec<usize> = like
                .iter()
                .filter(|(_, o)| place.is_some_and(|c| c.dist(o.center) <= Outline::NEAR))
                .map(|(j, _)| *j)
                .collect();
            let path = match (here.as_slice(), like.as_slice()) {
                ([one], _) => *one,
                ([], [one]) => one.0,
                _ => continue,
            };
            let id = &self.shapes[path].id;
            let parts: Vec<usize> =
                (0..self.shapes.len()).filter(|&j| self.shapes[j].id == *id).collect();
            let left = parts.iter().all(|&j| {
                let p = &self.shapes[j].params;
                p.kind == Some(Kind::Skip) && !p.locked() && !p.hidden()
            });
            if left && !out.contains(&path) {
                out.extend(parts);
            }
        }
        out
    }

    /// [`Self::lettering`]; `node` is its element when the caller has the
    /// document parsed already (saving a parse of the whole SVG).
    pub(super) fn lettering_at(
        &self,
        index: usize,
        node: Option<roxmltree::Node>,
    ) -> Option<TextSpec> {
        let s = self.shapes.get(index)?;
        if !self.lettering_ids.contains(&s.id) {
            return None;
        }
        let kind = s.params.kind.unwrap_or(Kind::Fill);
        if let Ok(memo) = self.lettering_memo.lock()
            && let Some((rev, color, k, spec)) = memo.get(&s.id)
            && *rev == self.rev
            && *color == s.color
            && *k == kind
        {
            return Some(spec.clone());
        }
        let spec = match node {
            Some(n) if n.attribute("id") == Some(s.id.as_str()) => lettering_of(n, s)?,
            _ => self.read_lettering(s)?,
        };
        if let Ok(mut memo) = self.lettering_memo.lock() {
            // (A new revision: nothing older is worth keeping.)
            if memo.values().any(|(rev, ..)| *rev != self.rev) {
                memo.clear();
            }
            memo.insert(s.id.clone(), (self.rev, s.color, kind, spec.clone()));
        }
        Some(spec)
    }

    /// [`Self::lettering`], read from the SVG (a parse of the whole document).
    fn read_lettering(&self, s: &crate::svg::Shape) -> Option<TextSpec> {
        let doc = crate::svg::parse_xml(&self.xml).ok()?;
        let n = doc.descendants().find(|n| {
            n.is_element()
                && n.tag_name().name() == "text"
                && n.attribute("id") == Some(s.id.as_str())
        })?;
        lettering_of(n, s)
    }

    /// Re-set lettering with new settings, keeping its place, transform and id.
    pub fn set_lettering(&mut self, index: usize, spec: &TextSpec) -> Result<()> {
        self.set_lettering_placed(index, spec, None)
    }

    /// Lettering scaled as a shape (by its frame's handles, the Scale tool)
    /// is drawn bigger by its transform while its settings still say the
    /// height it was set at. Its scale is taken out of the transform into
    /// them instead: the letter height by the scale up and down, tracking,
    /// kerning by the scale across, the arc's radius likewise, and an
    /// uneven scale as its horizontal scale, leaving the transform to say
    /// only where it is and how it's turned. (Not lettering on a path, which
    /// the path places; nor scaled askew, or past what the settings allow,
    /// which only the transform can say.)
    pub(super) fn fold_lettering_scale(&mut self, index: usize) -> Result<()> {
        let Some(spec) = self.lettering(index) else {
            return Ok(());
        };
        if spec.path.is_some() {
            return Ok(());
        }
        // Saved BX lettering opened without its BX font installed keeps its
        // original digitized stitches in `s.stitches`; folding the scale would
        // re-set the text in a fallback outline font and discard them.
        if self.shapes[index].stitches.is_some() && !crate::formats::bx::is_stitch_font(&spec.font) {
            return Ok(());
        }
        let s = &self.shapes[index];
        let doc = crate::svg::parse_xml(&self.xml).context("parsing document")?;
        let Some(n) = doc.descendants().find(|n| {
            n.is_element()
                && n.tag_name().name() == "text"
                && n.attribute("id") == Some(s.id.as_str())
        }) else {
            return Ok(());
        };
        let Some(t) = n.attribute("transform") else {
            return Ok(());
        };
        let mut m = super::edit::parse_transform(t);
        if let Some((h, v)) = spec.glyph_scale() {
            m = affine_mul(m, [1.0 / h, 0.0, 0.0, 1.0 / v, 0.0, 0.0]);
        }
        drop(doc);
        let (sx, sy) = (m[0].hypot(m[1]), m[2].hypot(m[3]));
        let square = (m[0] * m[2] + m[1] * m[3]).abs() <= 1e-6 * sx * sy;
        if !square
            || sx <= 1e-9
            || sy <= 1e-9
            || ((sx - 1.0).abs() < 1e-4 && (sy - 1.0).abs() < 1e-4)
        {
            return Ok(());
        }
        let mut new = spec.clone();
        new.size_mm = spec.size_mm * sy;
        new.spacing_mm = spec.spacing_mm * sx;
        new.arc_mm = spec.arc_mm * sy;
        new.h_scale = spec.h_scale * sx / sy;
        new.kern = spec.kern.iter().map(|&(k, mm)| (k, mm * sx)).collect();
        if !(20.0..=400.0).contains(&new.h_scale) {
            return Ok(());
        }
        let placed = affine_mul(m, [1.0 / sx, 0.0, 0.0, 1.0 / sy, 0.0, 0.0]);
        self.set_lettering_placed(index, &new, Some(placed))
    }

    /// Fast path for live typing / lettering edits: re-parse only this `<text>`
    /// element wrapped in its root `<svg>` and ancestor `<g>` open tags instead
    /// of re-parsing the entire document. Returns `Ok(true)` when applied, or
    /// `Ok(false)` to fall back to `sync()` + full `import()`.
    fn try_set_lettering_incremental(
        &mut self,
        index: usize,
        spec: &TextSpec,
        placed: Option<Affine>,
    ) -> Result<bool> {
        if self.renaming.is_some()
            || self.xml.contains("<style")
            || self.xml.contains(":style")
            || self.xml.contains("<defs")
            || self.xml.contains(":defs")
            || self.xml.contains("<use")
            || self.xml.contains("<!ENTITY")
        {
            return Ok(false);
        }
        if !crate::svg::font_lacks(&spec.font, &spec.text).is_empty()
            || !crate::svg::font_lacks(&spec.font, &spec.case.apply(&spec.text)).is_empty()
        {
            return Ok(false);
        }
        let Some(s) = self.shapes.get(index) else {
            return Ok(false);
        };
        let id = s.id.clone();
        if id.is_empty()
            || !self.lettering_ids.contains(&id)
            || s.is_single_line()
            || self
                .removed_parts
                .contains(&(id.clone(), crate::svg::Part::Fill))
            || self.shapes.iter().filter(|sh| sh.id == id).count() != 1
        {
            return Ok(false);
        }
        let (range, el, mini, next_group) = {
            let Ok(doc) = crate::svg::parse_xml(&self.xml) else {
                return Ok(false);
            };
            let root = doc.root_element();
            let (hw, hh) = self.settings.hoop;
            if let Some((w, h)) = super::hoop_canvas(root)
                && ((w - hw).abs() > 1e-6 || (h - hh).abs() > 1e-6)
            {
                return Ok(false);
            }
            if root.attribute("class").is_some() || has_clip_path(root) {
                return Ok(false);
            }
            let Some(n) = doc.descendants().find(|n| {
                n.is_element()
                    && n.tag_name().name() == "text"
                    && n.attribute("id") == Some(id.as_str())
            }) else {
                return Ok(false);
            };
            if n.attribute("class").is_some() || has_clip_path(n) {
                return Ok(false);
            }
            let mut ancestors: Vec<(&str, &str)> = Vec::new();
            let mut cur = n.parent_element();
            while let Some(a) = cur {
                if a == root {
                    break;
                }
                if a.tag_name().name() != "g"
                    || a.attribute("class").is_some()
                    || has_clip_path(a)
                {
                    return Ok(false);
                }
                let Some((open, tag_name)) = open_tag(&self.xml[a.range()]) else {
                    return Ok(false);
                };
                ancestors.push((open, tag_name));
                cur = a.parent_element();
            }
            if cur != Some(root) {
                return Ok(false);
            }
            ancestors.reverse();
            let Some((root_open, root_name)) = open_tag(&self.xml[root.range()]) else {
                return Ok(false);
            };

            let was = lettering_of(n, s).and_then(|l| l.glyph_scale());
            let transform = placed
                .or_else(|| {
                    n.attribute("transform").map(|t| {
                        let mut m = super::edit::parse_transform(t);
                        if let Some((h, v)) = was {
                            m = affine_mul(m, [1.0 / h, 0.0, 0.0, 1.0 / v, 0.0, 0.0]);
                        }
                        m
                    })
                })
                .and_then(|m| {
                    let same = m
                        .iter()
                        .zip(crate::geom::IDENTITY)
                        .all(|(a, b)| (a - b).abs() < 1e-9);
                    (!same).then(|| super::edit::fmt_matrix(m))
                });
            let mut range = n.range();
            let mut arc_id = None;
            if let Some(prev) = n.prev_sibling_element()
                && prev.tag_name().name() == "path"
                && prev
                    .attribute("id")
                    .is_some_and(|i| i.starts_with("tl-arc-"))
            {
                range.start = prev.range().start;
                arc_id = prev.attribute("id").map(str::to_string);
            }
            let (arc_id, next_group) = match arc_id {
                Some(a) => (a, self.next_group),
                None => {
                    let ng = self.next_group + 1;
                    (format!("tl-arc-{ng}"), ng)
                }
            };
            let el = spec.element(&id, &arc_id, transform.as_deref());
            let mut mini = String::with_capacity(root_open.len() + el.len() + 128);
            mini.push_str(root_open);
            for &(open, _) in &ancestors {
                mini.push_str(open);
            }
            mini.push_str(&el);
            for &(_, name) in ancestors.iter().rev() {
                mini.push_str("</");
                mini.push_str(name);
                mini.push('>');
            }
            mini.push_str("</");
            mini.push_str(root_name);
            mini.push('>');
            (range, el, mini, next_group)
        };
        let Ok((mut new_shapes, mini_tree)) = svg::load_with_tree(mini.as_bytes()) else {
            return Ok(false);
        };
        // (Nothing drawn, as where a path has no room for a letter: the
        // whole document read again would find the same, twice over, and
        // a bracket dragged there asks every time it moves.)
        if new_shapes.is_empty() {
            bail!("the font draws nothing for that text");
        }
        if new_shapes.len() != 1 || new_shapes[0].id != id || new_shapes[0].is_single_line() {
            return Ok(false);
        }
        super::translate(&mut new_shapes, -self.offset);
        let new_shape = new_shapes.pop().unwrap();
        self.next_group = next_group;
        self.xml.replace_range(range, &el);
        self.rev = super::next_rev();
        self.plan_rev = self.rev;
        let s = &mut self.shapes[index];
        s.geometry = new_shape.geometry;
        s.origin = new_shape.origin;
        // (A BX font's letters: see `formats::bx`. None for others.)
        s.stitches = new_shape.stitches;
        s.params.kind = Some(spec.kind);
        s.color = spec.color;
        s.paint = spec.color;
        self.text_trees.insert(id, std::sync::Arc::new(mini_tree));
        Ok(true)
    }

    /// [`Self::set_lettering`], put where `placed` says (its transform, less
    /// its glyph scale) instead of where it is.
    /// Put the lettering on the path in `spec` (which is drawn about its
    /// middle), that middle at `center_mm`: it stays the object it was, its
    /// name, settings, group and place in the order with it.
    pub fn put_lettering_on_path(
        &mut self,
        index: usize,
        spec: &TextSpec,
        center_mm: (f64, f64),
    ) -> Result<()> {
        self.sync()?;
        let id = self.shapes.get(index).ok_or_else(|| anyhow!("no object {index}"))?.id.clone();
        let at = affine_mul(
            affine_mul(self.root_transform()?, self.mm_to_user()?),
            crate::geom::translation(P::new(center_mm.0, center_mm.1)),
        );
        // (Within the groups it's in, which place it too.)
        let group = {
            let doc = crate::svg::parse_xml(&self.xml).context("parsing document")?;
            let ids = std::slice::from_ref(&id);
            self.parent_transforms(&super::elements_by_id(&doc), ids)?
                .remove(&id)
                .and_then(affine_inv)
                .ok_or_else(|| anyhow!("its group is flattened to nothing"))?
        };
        let placed = affine_mul(group, at);
        self.set_lettering_placed(index, spec, Some(placed))
    }

    fn set_lettering_placed(
        &mut self,
        index: usize,
        spec: &TextSpec,
        placed: Option<Affine>,
    ) -> Result<()> {
        // (Nor only spaces: a text element with no letters has no outline,
        // and its object would be gone. The studio keeps the letters it
        // had, hidden, while all of them are deleted mid-edit.)
        if spec.text.trim().is_empty() {
            bail!("lettering can't be empty; delete the object instead");
        }
        if self.try_set_lettering_incremental(index, spec, placed)? {
            return Ok(());
        }
        let uid = self
            .shapes
            .get(index)
            .ok_or_else(|| anyhow!("no object {index}"))?
            .uid;
        self.sync()?;
        let s = self
            .shapes
            .iter()
            .find(|s| s.uid == uid)
            .ok_or_else(|| anyhow!("object vanished"))?;
        let id = s.id.clone();
        let doc = crate::svg::parse_xml(&self.xml).context("parsing document")?;
        let n = doc
            .descendants()
            .find(|n| {
                n.is_element()
                    && n.tag_name().name() == "text"
                    && n.attribute("id") == Some(id.as_str())
            })
            .ok_or_else(|| anyhow!("that object isn't lettering"))?;
        // Where it's been put: its transform, less the glyph scale it was
        // written with (which a move or a turn since has folded into one
        // matrix with the rest).
        let was = lettering_of(n, s).and_then(|l| l.glyph_scale());
        let transform = placed
            .or_else(|| {
                n.attribute("transform").map(|t| {
                    let mut m = super::edit::parse_transform(t);
                    if let Some((h, v)) = was {
                        m = affine_mul(m, [1.0 / h, 0.0, 0.0, 1.0 / v, 0.0, 0.0]);
                    }
                    m
                })
            })
            .and_then(|m| {
                let same = m
                    .iter()
                    .zip(crate::geom::IDENTITY)
                    .all(|(a, b)| (a - b).abs() < 1e-9);
                (!same).then(|| super::edit::fmt_matrix(m))
            });
        // The arc path sits right before the text, sharing its group.
        let mut range = n.range();
        let mut arc_id = None;
        if let Some(prev) = n.prev_sibling_element()
            && prev.tag_name().name() == "path"
            && prev
                .attribute("id")
                .is_some_and(|i| i.starts_with("tl-arc-"))
        {
            range.start = prev.range().start;
            arc_id = prev.attribute("id").map(str::to_string);
        }
        let arc_id = arc_id.unwrap_or_else(|| {
            self.next_group += 1;
            format!("tl-arc-{}", self.next_group)
        });
        // Keep the stitch settings already in the id.
        let el = spec.element(&id, &arc_id, transform.as_deref());
        drop(doc);
        let before = self.xml.clone();
        self.xml.replace_range(range, &el);
        let map = self.uid_map(&HashMap::new());
        self.import(&map)?;
        // (Text the font draws nothing for has no outline, and its object
        // isn't there to give back: the document is put as it was, and
        // the caller told, instead of the text vanishing.)
        let Some(s) = self.shapes.iter_mut().find(|s| s.uid == uid) else {
            self.xml = before;
            self.import(&map)?;
            bail!("the font draws nothing for that text");
        };
        s.params.kind = Some(spec.kind);
        s.color = spec.color;
        s.paint = spec.color;
        Ok(())
    }
}

/// The start tag `<name ...>` and its qualified tag name at the start of
/// `slice`, or `None` if it is self-closing or malformed.
fn open_tag(slice: &str) -> Option<(&str, &str)> {
    if !slice.starts_with('<') {
        return None;
    }
    let mut quote = None;
    for (i, c) in slice.char_indices() {
        match (quote, c) {
            (None, '"' | '\'') => quote = Some(c),
            (Some(q), c) if c == q => quote = None,
            (None, '>') => {
                let tag = &slice[..=i];
                if tag.ends_with("/>") {
                    return None;
                }
                let name_end = tag[1..]
                    .find(|c: char| c.is_whitespace() || c == '>' || c == '/')
                    .unwrap_or(0);
                let name = &tag[1..1 + name_end];
                return (!name.is_empty()).then_some((tag, name));
            }
            _ => {}
        }
    }
    None
}

fn has_clip_path(n: roxmltree::Node) -> bool {
    n.attribute("clip-path").is_some()
        || n.attribute("style")
            .is_some_and(|s| s.to_ascii_lowercase().contains("clip-path"))
}

/// Are a `<text>`'s spaces kept (as all text set since they were is)?
fn spaces_kept(n: roxmltree::Node) -> bool {
    let xml_space = ("http://www.w3.org/XML/1998/namespace", "space");
    n.ancestors().find_map(|a| a.attribute(xml_space)) == Some("preserve")
}

/// The words of a `<text>` ZigZag wrote. Lines are tspans; a textPath
/// holds one line.
fn set_text(n: roxmltree::Node) -> String {
    let words = |n: roxmltree::Node| -> String {
        n.descendants().filter(|d| d.is_text()).filter_map(|d| d.text()).collect()
    };
    let mut spans: Vec<String> = n
        .children()
        .filter(|c| c.is_element() && c.tag_name().name() == "tspan")
        .map(words)
        .collect();
    if spans.is_empty() {
        spans.push(words(n));
    }
    // (Text from before spaces were kept is read as it's drawn, its spaces
    // collapsed: see `as_drawn`.)
    if !spaces_kept(n) {
        as_drawn(&mut spans);
    }
    spans.join("\n")
}

/// The lettering settings recorded on a `<text>` element (`s` is its shape).
fn lettering_of(n: roxmltree::Node, s: &crate::svg::Shape) -> Option<TextSpec> {
    if n.tag_name().name() != "text" {
        return None;
    }
    let kind = s.params.kind.unwrap_or(Kind::Fill);
    let Some(data) = n.attribute("data-tl-lettering") else {
        // Text that has been through Illustrator: what's in its id.
        let mut spec = TextSpec::from_id(&s.id, s.color, kind)?;
        if !spaces_kept(n) {
            let mut lines: Vec<String> = spec.text.split('\n').map(str::to_string).collect();
            as_drawn(&mut lines);
            spec.text = lines.join("\n");
        }
        return Some(spec);
    };
    let mut spec = TextSpec::parse_data(data, set_text(n), s.color, kind);
    if data.contains("onpath=1")
        && let Some(prev) = n.prev_sibling_element()
        && prev.tag_name().name() == "path"
        && let Some(d) = prev.attribute(WHOLE_PATH).or_else(|| prev.attribute("d"))
    {
        // The baseline, back in design units.
        let mut p = crate::bezier::from_svg_d(d);
        for sp in &mut p {
            for a in &mut sp.anchors {
                a.p = a.p * 10.0;
                a.h_in = a.h_in * 10.0;
                a.h_out = a.h_out * 10.0;
            }
        }
        if spec.path_flip {
            p = p.iter().map(crate::bezier::reversed).collect();
        }
        spec.path = Some(p);
    }
    // Case was applied when set; what's stored is the set text. Keep
    // the setting but show the text as it is.
    Some(spec)
}

impl Document {
    /// Type › Create Outlines: the lettering becomes an ordinary shape of
    /// its glyph outlines (no longer editable as text), keeping its stitch
    /// settings and place in the order. Returns the new object's index.
    pub fn expand_lettering(&mut self, index: usize) -> Result<usize> {
        // (Settings not written into the file yet, any object's, would be
        // lost as it's read again below.)
        let uid = self.shapes.get(index).map(|s| s.uid);
        self.sync()?;
        let index = self.shapes.iter().position(|s| Some(s.uid) == uid).unwrap_or(index);
        let Some(spec) = self.lettering(index) else {
            bail!("that object isn't lettering");
        };
        let s = &self.shapes[index];
        let Geometry::Fill { rings, rule } = &s.geometry else {
            // (A single-line font's letters are lines, with no outline.)
            bail!("the lettering has no outlines: its font draws letters as single lines");
        };
        // The glyph outlines as drawn (curves come flattened finely; a
        // refit would round the sharp corners of letters like A and V).
        let path = crate::bezier::from_rings(rings, 0.0);
        // (Filled as the text is: a letter its font draws in overlapping
        // pieces, the bar of an A laid over its legs, has no holes there.)
        // In its thread: that's said apart from the fill only where the two
        // differ.
        let [r, g, b] = s.color;
        let rule = match rule {
            crate::geom::FillRule::NonZero => "nonzero",
            crate::geom::FillRule::EvenOdd => "evenodd",
        };
        let paint = format!("fill=\"#{r:02x}{g:02x}{b:02x}\" fill-rule=\"{rule}\" stroke=\"none\"");
        let (color, params) = (s.color, s.params.clone());
        // (A BX font's letters are stitches: the outlines keep them, as
        // stitches edited by hand would be.)
        let stitched = s.stitches.as_ref().map(|st| st.placed(s.origin));
        // The text stays recorded in the name, for Convert to Text.
        let words = svg::name_words(&s.id);
        let base = words
            .iter()
            .filter(|w| w.as_str() != "text")
            .cloned()
            .collect::<Vec<_>>()
            .join("_");
        let name = format!(
            "{}_outlines_{}",
            if base.is_empty() { "text" } else { &base },
            spec.id_tokens().join("_")
        );
        // (Finely enough that they're sewn as the text was: moved by half
        // a thousandth of a millimeter, a point can cost or gain a stitch.)
        let id = self.insert_shape_painted(&path, Some(index), &name, &paint, 6)?;
        let uid_old = self.shapes[index].uid;
        let map = self.uid_map(&HashMap::new());
        self.import(&map)?;
        // (In the text's place, wherever it's sewn.)
        self.sew_before(&id, uid_old)?;
        if let Some(old) = self.shapes.iter().position(|s| s.uid == uid_old) {
            self.delete(old)?;
        }
        let i = self
            .shapes
            .iter()
            .position(|s| s.id == id)
            .ok_or_else(|| anyhow!("outlines vanished"))?;
        self.shapes[i].params = params;
        self.shapes[i].color = color;
        self.shapes[i].paint = color;
        if let Some(runs) = stitched {
            let at = crate::edited::Stitches::at_origin(&runs, self.shapes[i].origin);
            self.set_stitches(i, at);
        }
        Ok(i)
    }

    /// [`Document::expand_lettering`], a shape for each letter (an i with
    /// its dot, a letter drawn in overlapping pieces whole), in a group.
    /// Returns their indices and the group's id: one shape and no group
    /// for a text of one letter.
    pub fn expand_by_letter(&mut self, index: usize) -> Result<(Vec<usize>, Vec<String>)> {
        let letters = self.ring_letters(index);
        let j = self.expand_lettering(index)?;
        if letters.iter().collect::<std::collections::BTreeSet<_>>().len() < 2 {
            return Ok((vec![j], Vec::new()));
        }
        self.release_as(&[j], &|path| {
            if path.len() != letters.len() {
                return None;
            }
            let mut own: std::collections::BTreeMap<usize, crate::bezier::BezPath> = Default::default();
            for (sub, &k) in path.iter().zip(&letters) {
                own.entry(k).or_default().push(sub.clone());
            }
            Some(own.into_values().collect())
        })
    }

    /// Convert editable lettering to separately adjustable outlines. Keep
    /// the source on the group for Type › Convert to Text, even after save.
    pub fn separate_letters(&mut self, index: usize) -> Result<(Vec<usize>, Vec<String>)> {
        let spec = self.lettering(index).ok_or_else(|| anyhow!("not lettering"))?;
        let (made, mut groups) = self.expand_by_letter(index)?;
        if let Some(id) = groups.first_mut() {
            *id = self.record_text(id, &spec)?;
        }
        Ok((made, groups))
    }

    /// Which glyph each ring of text `index`'s outline is of.
    fn ring_letters(&self, index: usize) -> Vec<usize> {
        let Some(Geometry::Fill { rings, .. }) = self.shapes.get(index).map(|s| &s.geometry) else {
            return Vec::new();
        };
        // (They come a glyph after another, each as many as it's drawn with.)
        let boxes = self.glyph_boxes(index);
        let counted: Vec<usize> = boxes.iter().enumerate().flat_map(|(k, g)| std::iter::repeat_n(k, g.rings)).collect();
        if counted.len() == rings.len() {
            return counted;
        }
        let places = self.letter_places(index, &[]);
        rings
            .iter()
            .map(|r| {
                let mut b = crate::geom::Bounds::empty();
                r.iter().for_each(|&p| b.add(p));
                crate::design::letter_at(&places, b.center()).unwrap_or(0)
            })
            .collect()
    }

    /// The id that records the text shape `k` was made from: its own, or a
    /// group's around it (Illustrator's Create Outlines makes a group of
    /// glyphs and gives it the text's name).
    fn type_source(&self, k: usize) -> Option<String> {
        let s = self.shapes.get(k)?;
        if self.lettering_ids.contains(&s.id) {
            return None;
        }
        std::iter::once(&s.id)
            .chain(s.groups.iter().rev())
            .chain(std::iter::once(&s.label))
            .find(|id| has_type_tokens(id))
            .cloned()
    }

    /// Record in group `id`'s id the text its shapes were made from, as
    /// Illustrator does, for Convert to Text.
    pub(super) fn record_text(&mut self, id: &str, spec: &TextSpec) -> Result<String> {
        self.sync()?;
        let (range, new) = {
            let doc = crate::svg::parse_xml(&self.xml).context("parsing document")?;
            let g = doc
                .descendants()
                .find(|n| n.tag_name().name() == "g" && n.attribute("id") == Some(id))
                .ok_or_else(|| anyhow!("there's no group {id}"))?;
            let at = g.attributes().find(|a| a.name() == "id").expect("has id").range_value();
            // (Two texts that say the same are told apart by their ids.)
            let base = format!("{}_{}", svg::name_words(id).join("_"), spec.id_tokens().join("_"));
            let taken: std::collections::HashSet<&str> =
                doc.descendants().filter_map(|n| n.attribute("id")).collect();
            let new = std::iter::once(base.clone())
                .chain((2..).map(|k| format!("{base}_#{k}")))
                .find(|id| !taken.contains(id.as_str()))
                .expect("some id is free");
            (at, new)
        };
        self.xml.replace_range(range, &super::xml_escape(&new));
        self.read_again()?;
        Ok(new)
    }

    /// True if shape `k` is outlines that can become text again.
    pub fn records_text(&self, k: usize) -> bool {
        self.type_source(k).is_some()
    }

    /// Type › Convert to Text: outlines that record the text they came from
    /// (ZigZag's Create Outlines, or Illustrator's) become that text again,
    /// editable, with the outlines' stitch settings, centered where they were
    /// and in their place in the sewing order. Every outline from the same
    /// text goes (Illustrator makes one per letter). Point edits made to the
    /// outlines don't carry over. Returns the new text's index.
    pub fn restore_lettering(&mut self, index: usize) -> Result<usize> {
        let src = self
            .type_source(index)
            .ok_or_else(|| anyhow!("these outlines don't record any text"))?;
        let uid = self.shapes[index].uid;
        self.sync()?;
        // (Syncing may have renamed things: look again. The object itself,
        // not any that says the same: two texts may.)
        let index = (0..self.shapes.len())
            .find(|&k| self.shapes[k].uid == uid && self.type_source(k).is_some())
            .ok_or_else(|| anyhow!("the outlines went away"))?;
        let src = self.type_source(index).unwrap_or(src);
        // (The steps of outlines broken apart each have a name of their
        // own, and record the same text in the same place.)
        let place = |k: usize| svg::shapes_bounds(&self.shapes[k..=k]);
        let (step, here) = (self.shapes[index].params.step, place(index));
        let same_place = |k: usize| {
            let b = place(k);
            [b.min.x - here.min.x, b.min.y - here.min.y, b.max.x - here.max.x, b.max.y - here.max.y]
                .iter()
                .all(|d| d.abs() < 0.1)
        };
        let members: Vec<usize> = (0..self.shapes.len())
            .filter(|&k| {
                self.type_source(k).is_some_and(|t| {
                    t == src
                        || (step.is_some()
                            && self.shapes[k].params.step.is_some()
                            && type_tokens(&t) == type_tokens(&src)
                            && same_place(k))
                })
            })
            .collect();
        // An appliqué's steps become the whole appliqué, with its cover's
        // settings and what was said after the last of them.
        let cover = members
            .iter()
            .copied()
            .filter(|&k| self.shapes[k].params.step == Some(crate::params::AppliqueStep::Cover))
            .next_back();
        let s = &self.shapes[cover.unwrap_or(index)];
        let spec = TextSpec::from_id(&src, s.color, s.params.kind.unwrap_or(Kind::Fill))
            .ok_or_else(|| anyhow!("the text recorded there can't be read"))?;
        let mut params = s.params.clone();
        if params.step.take().is_some() {
            params.keep = None;
            let first = &self.shapes[members[0]].params;
            (params.trim_before, params.via) = (first.trim_before, first.via.clone());
            if cover.is_none() {
                params.stop = None;
            }
        }
        let picked: Vec<crate::svg::Shape> =
            members.iter().map(|&k| self.shapes[k].clone()).collect();
        let c = svg::shapes_bounds(&picked).center();
        let at = members[0];
        let words: Vec<String> = svg::name_words(&src)
            .into_iter()
            .filter(|w| w != "outlines" && w != "text")
            .collect();
        let name = format!(
            "text_{}",
            if words.is_empty() {
                "lettering".into()
            } else {
                words.join("_")
            }
        );
        self.delete_many(&members)?;
        // An Illustrator outline group left empty goes too.
        self.drop_empty_groups(|id| id == src)?;
        let j = self.add_lettering_named(&spec, (c.x / 10.0, c.y / 10.0), Some(&name))?;
        Ok(self.settle_new_text(j, params, at))
    }

    /// Remove groups chosen by `which` that draw nothing any more (a text's
    /// invisible baseline path doesn't count).
    fn drop_empty_groups(&mut self, which: impl Fn(&str) -> bool) -> Result<()> {
        let mut ranges: Vec<std::ops::Range<usize>> = {
            let doc = crate::svg::parse_xml(&self.xml).context("parsing document")?;
            doc.descendants()
                .filter(|n| n.is_element() && n.tag_name().name() == "g")
                .filter(|n| n.attribute("id").is_some_and(&which))
                .filter(|n| {
                    !n.descendants().any(|d| {
                        d.is_element()
                            && super::DRAWABLE.contains(&d.tag_name().name())
                            && !d.attribute("id").is_some_and(|i| i.starts_with("tl-arc-"))
                    })
                })
                .map(|n| n.range())
                .collect()
        };
        if ranges.is_empty() {
            return Ok(());
        }
        // Keep outermost non-overlapping ranges only.
        ranges.sort_by_key(|r| (r.start, std::cmp::Reverse(r.end)));
        let mut outer: Vec<(std::ops::Range<usize>, String)> = Vec::new();
        for r in ranges {
            if outer.last().is_none_or(|(o, _)| r.start >= o.end) {
                outer.push((r, String::new()));
            }
        }
        self.xml = super::apply_edits(&self.xml, outer);
        Ok(())
    }

    /// After adding text to stand in for another object: its stitch settings,
    /// and its place in the sewing order. Returns its index.
    fn settle_new_text(&mut self, j: usize, params: crate::params::Params, at: usize) -> usize {
        self.shapes[j].params = params;
        let s = self.shapes.remove(j);
        let at = at.min(self.shapes.len());
        self.shapes.insert(at, s);
        at
    }

    /// Live type that has been through Illustrator (its record in its id,
    /// ZigZag's own attributes gone, Illustrator's idea of the layout)
    /// becomes ZigZag text again on opening: the recorded settings, centered
    /// where it was, at its rotation, in its place in the sewing order.
    pub(super) fn adopt_foreign_lettering(&mut self) -> Result<()> {
        let ids: Vec<String> = {
            let doc = crate::svg::parse_xml(&self.xml).context("parsing document")?;
            doc.descendants()
                .filter(|n| {
                    n.is_element()
                        && n.tag_name().name() == "text"
                        && n.attribute("data-tl-lettering").is_none()
                })
                .filter_map(|n| n.attribute("id"))
                .filter(|id| has_type_tokens(id))
                .map(str::to_string)
                .collect()
        };
        if ids.is_empty() {
            return Ok(());
        }
        let tree = self.parsed()?;
        let angles: HashMap<String, f64> = ids
            .iter()
            .filter_map(|id| {
                let t = tree.node_by_id(id)?.abs_transform();
                Some((id.clone(), (t.ky as f64).atan2(t.sx as f64).to_degrees()))
            })
            .collect();
        drop(tree);
        for id in ids {
            let Some(i) = self.shapes.iter().position(|s| s.id == id) else {
                continue;
            };
            let s = &self.shapes[i];
            let Some(spec) = TextSpec::from_id(&id, s.color, s.params.kind.unwrap_or(Kind::Fill))
            else {
                continue;
            };
            let params = s.params.clone();
            let c = svg::shapes_bounds(&self.shapes[i..=i]).center();
            self.delete(i)?;
            self.drop_empty_groups(|g| g.starts_with("tl-lettering-"))?;
            let j = self.add_lettering_named(&spec, (c.x / 10.0, c.y / 10.0), Some(&id))?;
            let j = self.settle_new_text(j, params, i);
            let angle = angles.get(&id).copied().unwrap_or(0.0);
            if angle.abs() > 0.05 {
                // The recorded route is already where it goes: the rotation
                // that turns the text into place mustn't turn it again.
                let via = self.shapes[j].params.via.take();
                let uid = self.shapes[j].uid;
                self.transform(&[j], crate::geom::rotate_about(c, angle))?;
                if let Some(k) = self.shapes.iter().position(|s| s.uid == uid) {
                    self.shapes[k].params.via = via;
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_lettering_uses_the_last_font_setting_or_the_default() {
        let read = |data| TextSpec::parse_data(data, "A".into(), [0; 3], Kind::Satin).font;
        assert_eq!(
            read("font=Arial;size=8;font=Times New Roman"),
            "Times New Roman"
        );
        assert_eq!(read("size=8"), default_font());
    }

    #[test]
    fn the_fonts_offered_leave_out_the_systems_own() {
        // (A Mac has eighty-odd of them, an iPad sixty: `.Keycaps`,
        // `.SF Compact`, `.LastResort`…)
        let fonts = font_families();
        assert!(fonts.iter().all(|f| !f.starts_with('.')), "{fonts:?}");
        // And what a new text is set in is one of those offered, where
        // there are any.
        assert!(fonts.is_empty() || fonts.contains(&default_font()));
    }

    #[test]
    fn a_font_this_computer_hasnt_got_is_set_in_one_like_it() {
        // What kind of letters a font has, read from its letters (these
        // say nothing of themselves) or its own description.
        assert_eq!(svg::font_like("Dancing Script"), Some(svg::FontLike::Script));
        assert_eq!(svg::font_like("Oswald"), Some(svg::FontLike::Sans));
        assert_eq!(svg::font_like("Graduate"), Some(svg::FontLike::Serif));
        assert_eq!(svg::font_like("No Such Font Anywhere"), None);
        // Lettering in a script font names others like it after it…
        let set = |font: &str| {
            let mut d = Document::empty();
            let spec = TextSpec {
                text: "Ivy".into(),
                font: font.into(),
                ..TextSpec::default()
            };
            d.add_lettering(&spec, (0.0, 0.0)).unwrap();
            d
        };
        let saved = set("Satisfy").to_svg().unwrap();
        assert!(
            saved.contains(r#"font-family="'Satisfy', 'Dancing Script', cursive""#),
            "{saved}"
        );
        // …so on a computer without it (here, a font no one has), it's
        // drawn in one of those, and still says which font it's in.
        let gone = saved.replace("Satisfy", "Gone Script");
        let mut d = Document::from_svg(&gone, "t", None).unwrap();
        let spec = d.lettering(0).unwrap();
        assert_eq!(spec.font, "Gone Script");
        assert_eq!(spec.like, Some(svg::FontLike::Script));
        assert!(!d.shapes.is_empty(), "drawn");
        // Changed there, it's set in the stand-in (as Dancing Script is, at
        // that size) and keeps saying what the font is like.
        d.set_lettering(0, &TextSpec { size_mm: 12.0, ..spec.clone() }).unwrap();
        let mut dancing = set("Dancing Script");
        let like_it = TextSpec { size_mm: 12.0, ..dancing.lettering(0).unwrap() };
        dancing.set_lettering(0, &like_it).unwrap();
        let width = |d: &Document| svg::shapes_bounds(&d.shapes).width();
        assert!(
            (width(&d) - width(&dancing)).abs() < 0.02 * width(&dancing),
            "{} vs {}",
            width(&d),
            width(&dancing)
        );
        assert!(d.to_svg().unwrap().contains("'Gone Script', 'Dancing Script', cursive"));
    }

    #[test]
    fn a_font_name_with_a_digit_survives_the_svg() {
        // BX fonts are named for their size, e.g. "Rivermill Shelley 2 Inch".
        // Unquoted, the "2" isn't a CSS identifier, so usvg can't parse the
        // font-family list and draws the lettering in its default font.
        assert_eq!(
            quote_css_family("Rivermill Shelley 2 Inch", false),
            "'Rivermill Shelley 2 Inch'"
        );
        assert_eq!(quote_css_family("Arial", false), "'Arial'");
        assert_eq!(quote_css_family("sans-serif", false), "sans-serif");
        assert_eq!(quote_css_family("Satisfy", true), "'Satisfy'");
        // Written out, it's quoted, and still names the same font.
        let family = "Rivermill Shelley 2 Inch";
        let mut d = Document::empty();
        let spec = TextSpec {
            text: "Text".into(),
            font: family.into(),
            ..TextSpec::default()
        };
        d.add_lettering(&spec, (0.0, 0.0)).unwrap();
        let saved = d.to_svg().unwrap();
        assert!(
            saved.contains(r#"font-family="'Rivermill Shelley 2 Inch'""#),
            "{saved}"
        );
        let doc = crate::svg::parse_xml(&saved).unwrap();
        assert!(
            crate::svg::named_fonts(&doc)
                .iter()
                .any(|(f, _)| f == family),
            "{saved}"
        );
    }

    #[test]
    fn a_font_name_saved_without_quotes_is_read_as_that_font() {
        // As 0.1.27 saved lettering in a BX font named for its size: no
        // quotes, so it was drawn in the default font, with no stitches.
        let family = "Probe & Script 2 Inch";
        crate::formats::bx::insert_font(crate::formats::bx::test_font(family));
        let mut d = Document::empty();
        let spec = TextSpec { text: "HI".into(), font: family.into(), ..TextSpec::default() };
        let i = d.add_lettering(&spec, (0.0, 0.0)).unwrap();
        let sewn = d.shapes[i].stitches.as_ref().expect("the font's stitches").count();
        let saved = d.to_svg().unwrap();
        let quoted = "font-family=\"'Probe &amp; Script 2 Inch'\"";
        assert!(saved.contains(quoted), "{saved}");
        let stitches = {
            let doc = crate::svg::parse_xml(&saved).unwrap();
            let kept = doc.descendants().find_map(|n| n.attribute_node(crate::edited::ATTR)).unwrap();
            saved[kept.range()].to_string()
        };
        let old = saved
            .replace(quoted, "font-family=\"Probe &amp; Script 2 Inch\"")
            .replace(&stitches, "");
        let e = Document::from_svg(&old, "old", None).unwrap();
        let i = e.shapes.iter().position(|s| s.stitches.is_some()).expect("sewn in its font again");
        assert_eq!(e.shapes[i].stitches.as_ref().unwrap().count(), sewn);
        assert_eq!(e.lettering(i).unwrap().font, family);
        assert!(e.to_svg().unwrap().contains(quoted), "and kept so when it's saved");
        // Names that are read as they are stay as they were written, and
        // so does text that isn't ZigZag's.
        for xml in [
            r#"<svg><text data-tl-lettering="" font-family="Hershey Sans">A 2</text></svg>"#,
            r#"<svg><text data-tl-lettering="" font-family="'Exo 2', sans-serif">A</text></svg>"#,
            r#"<svg><text data-tl-lettering="" font-family="Écriture-B_2">A</text></svg>"#,
            r#"<svg><text font-family="Exo 2">A</text></svg>"#,
        ] {
            assert_eq!(families_quoted(xml), None, "{xml}");
        }
        assert_eq!(
            families_quoted(r#"<svg><text data-tl-lettering="" font-family="Exo 2">A</text><text font-family="Exo 2">B</text></svg>"#).unwrap(),
            r#"<svg><text data-tl-lettering="" font-family="'Exo 2'">A</text><text font-family="Exo 2">B</text></svg>"#
        );
    }

    #[test]
    fn lines_alignment_scale_and_case_round_trip() {
        let mut d = Document::empty();
        let spec = TextSpec {
            text: "camp\nfire".into(),
            size_mm: 6.0,
            leading: 1.2,
            align: Align::Left,
            h_scale: 120.0,
            v_scale: 90.0,
            case: Case::Upper,
            ..TextSpec::default()
        };
        let i = d.add_lettering(&spec, (0.0, 0.0)).unwrap();
        let b = svg::shapes_bounds(&d.shapes[i..=i]);
        // Two lines of 6 mm caps at 90% vertical scale, 1.2 leading:
        // about (6 + 7.2) × 0.9 = 11.9 mm tall.
        assert!((b.height() - 119.0).abs() < 12.0, "{}", b.height());
        let back = d.lettering(i).unwrap();
        assert_eq!(back.text, "CAMP\nFIRE", "case applied, lines kept");
        assert_eq!(back.align, Align::Left);
        assert_eq!(back.case, Case::Upper);
        assert!((back.h_scale - 120.0).abs() < 1e-9 && (back.v_scale - 90.0).abs() < 1e-9);
        assert!((back.leading - 1.2).abs() < 1e-9);
        let saved = d.to_svg().unwrap();
        let e = Document::from_svg(&saved, "t", None).unwrap();
        assert_eq!(e.lettering(0).unwrap().text, "CAMP\nFIRE");
        assert_eq!(Case::Title.apply("hello big WORLD"), "Hello Big World");
    }

    /// Text on a path with no end of its own (all there was before it
    /// could have one) is written just as it was.
    #[test]
    fn text_with_no_end_on_its_path_is_written_as_before() {
        let path = crate::bezier::from_svg_d("M -300 0 C -300 -150 300 -150 300 0");
        let closed = crate::bezier::ellipse(P::new(-200.0, -200.0), P::new(200.0, 200.0));
        for (path, flip) in [(&path, false), (&path, true), (&closed, false), (&closed, true)] {
            for (align, at) in [(Align::Left, 0.0), (Align::Center, 0.25), (Align::Right, 0.75)] {
                let spec = TextSpec {
                    path: Some(path.clone()),
                    path_flip: flip,
                    path_offset: at,
                    align,
                    ..TextSpec::default()
                };
                let el = spec.element("t", "tl-arc-1", None);
                // (As it was worked out: scaled point by point.)
                let mut p = path.clone();
                if flip {
                    p = p.iter().map(crate::bezier::reversed).collect();
                }
                for a in p.iter_mut().flat_map(|sp| &mut sp.anchors) {
                    a.p = a.p * 0.1;
                    a.h_in = a.h_in * 0.1;
                    a.h_out = a.h_out * 0.1;
                }
                let d = crate::bezier::to_svg_d(&p);
                let start = format!("<path id=\"tl-arc-1\" d=\"{d}\" fill=\"none\" stroke=\"none\"/>");
                assert!(el.starts_with(&start), "{el}");
                let offset = crate::params::fmt_num(at * 100.0);
                assert!(el.contains(&format!("startOffset=\"{offset}%\"")), "{el}");
                assert!(!el.contains(";end=") && !el.contains(WHOLE_PATH), "{el}");
                // Where it's aligned to in the room it's said to have is
                // where it was.
                let (s, e) = spec.path_span(path[0].closed);
                let anchor = match align {
                    Align::Left => s,
                    Align::Center => (s + e) / 2.0,
                    Align::Right => e,
                };
                assert!((anchor - at).abs() < 1e-9 && s >= 0.0 && e <= 1.0, "{align:?}");
            }
        }
    }

    /// Given an end, its letters are aligned between the two, and none are
    /// past them; round a circle they go on over its start. The whole path
    /// comes back from the file, as does its record in an id.
    #[test]
    fn text_has_its_room_along_its_path() {
        let mut d = Document::empty();
        let line = crate::bezier::line(P::new(-500.0, 0.0), P::new(500.0, 0.0));
        let spec = TextSpec {
            text: "HHH".into(),
            size_mm: 5.0,
            path: Some(line),
            path_offset: 0.2,
            path_end: Some(0.8),
            align: Align::Left,
            ..TextSpec::default()
        };
        let i = d.add_lettering(&spec, (0.0, 0.0)).unwrap();
        let bounds = |d: &Document| svg::shapes_bounds(&d.shapes[i..=i]);
        let left = bounds(&d);
        assert!((left.min.x + 300.0).abs() < 12.0, "{left:?}");
        for (align, want) in [(Align::Center, 0.0), (Align::Right, 300.0)] {
            d.set_lettering(i, &TextSpec { align, ..spec.clone() }).unwrap();
            let b = bounds(&d);
            let at = if align == Align::Center { b.center().x } else { b.max.x };
            assert!((at - want).abs() < 12.0, "{align:?}: {b:?}");
            assert!((b.width() - left.width()).abs() < 1.0);
        }
        // Too short for them all: those that fit. For none: as it was.
        d.set_lettering(i, &TextSpec { path_end: Some(0.27), ..spec.clone() }).unwrap();
        assert!(bounds(&d).width() < left.width() * 0.8, "{:?}", bounds(&d));
        assert!(d.set_lettering(i, &TextSpec { path_end: Some(0.2), ..spec.clone() }).is_ok());
        d.set_lettering(i, &spec).unwrap();
        let back = Document::from_svg(&d.to_svg().unwrap(), "t", None).unwrap();
        let again = back.lettering(0).unwrap();
        assert_eq!((again.path_offset, again.path_end), (0.2, Some(0.8)));
        let ends = again.path.as_ref().unwrap()[0].anchors.clone();
        assert!(ends[0].p.dist(P::new(-500.0, 0.0)) < 0.1, "{ends:?}");
        assert!(ends.last().unwrap().p.dist(P::new(500.0, 0.0)) < 0.1, "{ends:?}");
        let id = spec.id_tokens().join("_");
        let recorded = TextSpec::from_id(&id, spec.color, spec.kind).unwrap();
        assert_eq!((recorded.path_offset, recorded.path_end), (0.2, Some(0.8)));

        // Round a circle, across where it starts.
        let circle = crate::bezier::ellipse(P::new(-200.0, -200.0), P::new(200.0, 200.0));
        let round = TextSpec {
            text: "HHHHHH".into(),
            path: Some(circle.clone()),
            path_offset: 0.9,
            path_end: None,
            ..spec.clone()
        };
        let cut = d.add_lettering(&round, (0.0, 0.0)).unwrap();
        let cut_w = d.per_letter_area(cut);
        let whole = TextSpec { path_end: Some(0.9), ..round.clone() };
        assert_eq!(whole.path_span(true), (0.9, 1.9));
        d.set_lettering(cut, &whole).unwrap();
        assert!(d.per_letter_area(cut) > cut_w * 1.3, "the rest go on over the start");
        let some = TextSpec { path_end: Some(0.15), ..round };
        let (s, e) = some.path_span(true);
        assert!((s - 0.9).abs() < 1e-9 && (e - 1.15).abs() < 1e-9);
    }

    impl Document {
        /// How much the letters of `i` cover.
        fn per_letter_area(&self, i: usize) -> f64 {
            let Geometry::Fill { rings, .. } = &self.shapes[i].geometry else {
                panic!("no outlines");
            };
            let area = |r: &Vec<P>| {
                let next = r.iter().cycle().skip(1);
                r.iter().zip(next).map(|(a, b)| a.x * b.y - b.x * a.y).sum::<f64>() / 2.0
            };
            rings.iter().map(area).sum::<f64>().abs()
        }
    }

    /// Flipped, text keeps its place along its path: its room runs between
    /// the same two points, the other way.
    #[test]
    fn flipped_text_stays_where_it_is() {
        let open = crate::bezier::from_svg_d("M -300 0 C -300 -150 300 -150 300 0");
        let closed = crate::bezier::ellipse(P::new(-200.0, -100.0), P::new(200.0, 100.0));
        for path in [open, closed] {
            for (s, e) in [(0.1, 0.4), (0.55, 0.95)] {
                let mut spec = TextSpec {
                    path: Some(path.clone()),
                    path_offset: s,
                    path_end: Some(e),
                    ..TextSpec::default()
                };
                let ends = |t: &TextSpec| {
                    let m = t.measured_path().unwrap();
                    let (s, e) = t.path_span(m.closed);
                    (m.at(s).0, m.at(e).0)
                };
                let was = ends(&spec);
                spec.flip_path();
                let now = ends(&spec);
                assert!(spec.path_flip);
                assert!(was.0.dist(now.1) < 1.0 && was.1.dist(now.0) < 1.0, "{was:?} {now:?}");
                spec.flip_path();
                let again = ends(&spec);
                assert!(was.0.dist(again.0) < 1.0 && was.1.dist(again.1) < 1.0);
            }
        }
    }

    /// A copy of text on a path has a baseline of its own: it's text on a
    /// path still, and what's done to the original's doesn't move it.
    #[test]
    fn a_copy_of_text_on_a_path_has_its_own_path() {
        let mut d = Document::empty();
        let path = vec![crate::bezier::SubPath {
            anchors: vec![
                crate::bezier::Anchor::corner(P::new(-300.0, 0.0)),
                crate::bezier::Anchor::corner(P::new(0.0, -150.0)),
                crate::bezier::Anchor::corner(P::new(300.0, 0.0)),
            ],
            closed: false,
        }];
        let spec = TextSpec {
            text: "WAVE TEXT".into(),
            size_mm: 5.0,
            path: Some(path),
            align: Align::Left,
            ..TextSpec::default()
        };
        let i = d.add_lettering(&spec, (0.0, 0.0)).unwrap();
        let copies = d.duplicate(&[i], P::new(0.0, 400.0)).unwrap();
        assert_eq!(copies.len(), 1);
        let j = copies[0];
        let i = (0..d.shapes.len()).find(|&k| k != j).unwrap();
        let copy = d.lettering(j).expect("still text");
        assert!(copy.path.is_some(), "on a path of its own");
        let xml = d.to_svg().unwrap();
        assert_eq!(xml.matches("<path id=\"tl-arc-").count(), 2, "{xml}");
        assert_eq!(xml.matches("<textPath").count(), 2);
        // The original's room is cut short: the copy keeps all its letters.
        let was = svg::shapes_bounds(&d.shapes[j..=j]);
        let uid = d.shapes[j].uid;
        let mut short = d.lettering(i).unwrap();
        short.path_end = Some(0.5);
        d.set_lettering(i, &short).unwrap();
        d.sync().unwrap();
        let map = d.uid_map(&HashMap::new());
        d.import(&map).unwrap();
        let j = d.shapes.iter().position(|s| s.uid == uid).unwrap();
        let now = svg::shapes_bounds(&d.shapes[j..=j]);
        assert!((now.width() - was.width()).abs() < 1.0, "{} then {}", was.width(), now.width());
        assert_eq!(d.lettering(j).unwrap().text, "WAVE TEXT");
    }

    #[test]
    fn type_on_a_path_follows_it_and_round_trips() {
        let mut d = Document::empty();
        // A wave, 60 mm wide, in design units relative to the text origin.
        let path = vec![crate::bezier::SubPath {
            anchors: vec![
                crate::bezier::Anchor::corner(P::new(-300.0, 0.0)),
                crate::bezier::Anchor::corner(P::new(0.0, -150.0)),
                crate::bezier::Anchor::corner(P::new(300.0, 0.0)),
            ],
            closed: false,
        }];
        let spec = TextSpec {
            text: "WAVE TEXT".into(),
            size_mm: 5.0,
            path: Some(path.clone()),
            align: Align::Left,
            ..TextSpec::default()
        };
        let i = d.add_lettering(&spec, (0.0, 0.0)).unwrap();
        let b = svg::shapes_bounds(&d.shapes[i..=i]);
        assert!(b.width() > 250.0, "spread along the path: {}", b.width());
        assert!(b.height() > 100.0, "rises with the wave: {}", b.height());
        let back = d.lettering(i).unwrap();
        let p = back.path.clone().expect("path kept");
        assert_eq!(p[0].anchors.len(), 3);
        assert!(
            p[0].anchors[1].p.dist(P::new(0.0, -150.0)) < 1.0,
            "{:?}",
            p[0].anchors[1].p
        );
        // Flipped: still the same path when read back.
        let flipped = TextSpec {
            path_flip: true,
            ..back.clone()
        };
        d.set_lettering(i, &flipped).unwrap();
        let again = d.lettering(i).unwrap();
        assert!(again.path_flip);
        assert!(
            again.path.unwrap()[0].anchors[0]
                .p
                .dist(P::new(-300.0, 0.0))
                < 1.0
        );
        let saved = d.to_svg().unwrap();
        let e = Document::from_svg(&saved, "t", None).unwrap();
        assert!(e.lettering(0).unwrap().path.is_some());
    }

    #[test]
    #[ignore]
    fn bench_typing() {
        let mut d = Document::open(std::path::Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../examples/badge.svg"
        )))
        .unwrap();
        let i = d
            .add_lettering(
                &TextSpec {
                    text: "C".into(),
                    ..TextSpec::default()
                },
                (0.0, 30.0),
            )
            .unwrap();
        let mut spec = d.lettering(i).unwrap();
        let t = std::time::Instant::now();
        for ch in "AMPFIRE".chars() {
            spec.text.push(ch);
            d.set_lettering(i, &spec).unwrap();
        }
        let per = t.elapsed().as_secs_f64() * 1000.0 / 7.0;
        eprintln!("set_lettering: {per:.1} ms per keystroke");
        let t = std::time::Instant::now();
        let _ = d.plan();
        eprintln!("plan: {:.1} ms", t.elapsed().as_secs_f64() * 1000.0);
        let mut cache = crate::design::PlanCache::default();
        let _ = d.plan_cached(&mut cache);
        spec.text.push('S');
        d.set_lettering(i, &spec).unwrap();
        let t = std::time::Instant::now();
        let _ = d.plan_cached(&mut cache);
        eprintln!(
            "plan_cached after a keystroke: {:.1} ms",
            t.elapsed().as_secs_f64() * 1000.0
        );
    }

    #[test]
    fn kerning_stays_with_its_pair_as_the_text_changes() {
        // V–A kerned in each.
        for (was, at, now, want) in [
            ("AVA", 2, "AVA!", Some(2)),
            ("AVA", 2, "LAVA", Some(3)),
            ("AVA", 2, "VA", Some(1)),
            ("AVA", 2, "AV A", None),
            ("AVA", 2, "AVX", None),
            ("AVA", 2, "Tom", None),
            ("AVA", 2, "", None),
            ("AVA", 2, "AVA", Some(2)),
            ("Été VA", 5, "Un été VA", Some(8)),
        ] {
            let mut s = TextSpec { text: was.into(), kern: vec![(at, -0.4)], ..TextSpec::default() };
            s.retype(now);
            assert_eq!(s.text, now);
            let got: Vec<usize> = s.kern.iter().map(|(k, _)| *k).collect();
            assert_eq!(got, want.into_iter().collect::<Vec<_>>(), "{was:?} -> {now:?}");
        }
    }

    #[test]
    fn text_put_on_a_path_is_the_object_it_was() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="80mm" height="80mm" viewBox="0 0 80 80"><path id="under" d="M5 5h10v10h-10z" fill="#111"/><path id="over" d="M50 50h10v10h-10z" fill="#222"/></svg>"##;
        let mut d = Document::from_svg(svg, "t", None).unwrap();
        let spec = TextSpec { text: "AVA".into(), size_mm: 8.0, ..TextSpec::default() };
        let t = d.add_lettering(&spec, (0.0, 0.0)).unwrap();
        d.shapes[t].params.spacing = Some(0.61);
        d.shapes[t].params.trim = Some(true);
        d.rename(t, "motto").unwrap();
        d.group(&[1, 2]).unwrap();
        let t = d.text_objects()[0];
        d.transform(&[t], [0.0, 1.0, -1.0, 0.0, 30.0, 0.0]).unwrap();
        let t = d.text_objects()[0];
        let (uid, groups) = (d.shapes[t].uid, d.shapes[t].groups.clone());
        assert!(!groups.is_empty());
        let mut on = d.lettering(t).unwrap();
        on.path = Some(crate::bezier::from_svg_d("M-200 0L200 0"));
        d.put_lettering_on_path(t, &on, (12.0, -7.0)).unwrap();
        let s = &d.shapes[t];
        assert_eq!((s.uid, &s.groups), (uid, &groups));
        assert_eq!((s.params.spacing, s.params.trim), (Some(0.61), Some(true)));
        assert!(d.object_names()[t].contains("motto"));
        let b = crate::svg::shapes_bounds(std::slice::from_ref(s));
        assert!((b.max.y + 70.0).abs() < 6.0, "on the line: {b:?}");
    }

    #[test]
    fn kerning_moves_the_pair_and_round_trips() {
        let mut d = Document::empty();
        let spec = TextSpec {
            text: "AV".into(),
            size_mm: 10.0,
            ..TextSpec::default()
        };
        let i = d.add_lettering(&spec, (0.0, 0.0)).unwrap();
        let wide = svg::shapes_bounds(&d.shapes[i..=i]).width();
        let mut tight = spec.clone();
        tight.set_kern(1, -2.0);
        d.set_lettering(i, &tight).unwrap();
        let narrow = svg::shapes_bounds(&d.shapes[i..=i]).width();
        assert!(
            (wide - narrow - 20.0).abs() < 2.0,
            "2 mm tighter: {wide} -> {narrow}"
        );
        let back = d.lettering(i).unwrap();
        assert_eq!(back.kern, vec![(1, -2.0)]);
        assert!((back.kern_at(1) + 2.0).abs() < 1e-9);
        let saved = d.to_svg().unwrap();
        assert!(saved.contains("dx=\"0 -2\""), "{saved}");
        let e = Document::from_svg(&saved, "t", None).unwrap();
        assert_eq!(e.lettering(0).unwrap().kern, vec![(1, -2.0)]);
        // Zero removes it.
        let mut none = back.clone();
        none.set_kern(1, 0.0);
        assert!(none.kern.is_empty());
    }

    #[test]
    fn kerning_on_later_lines_moves_its_own_letter() {
        let set = |text: &str, kern: Vec<(usize, f64)>| {
            let mut d = Document::empty();
            let spec = TextSpec { text: text.into(), size_mm: 20.0, align: Align::Left, kern, ..TextSpec::default() };
            let i = d.add_lettering(&spec, (0.0, 0.0)).unwrap();
            (d, i)
        };
        // How far each letter of the last line is from the line's first.
        let places = |(d, i): &(Document, usize), from: usize| -> Vec<f64> {
            let boxes = d.glyph_boxes(*i);
            let x: Vec<f64> = boxes.iter().filter(|b| b.chars.start >= from).map(|b| b.left_mid().x).collect();
            assert_eq!(x.len(), 3);
            x.iter().map(|v| v - x[0]).collect()
        };
        for (text, from) in [("AB\nCDE", 3), ("AB\n\nCDE", 4)] {
            let plain = places(&set(text, vec![]), from);
            // Before the D, then before the E, the last letter of all.
            for at in [1, 2] {
                let kerned = places(&set(text, vec![(from + at, 5.0)]), from);
                for (k, (a, b)) in plain.iter().zip(&kerned).enumerate() {
                    let want = if k >= at { 50.0 } else { 0.0 };
                    assert!((b - a - want).abs() < 1.0, "{text:?} at {at}: {plain:?} -> {kerned:?}");
                }
            }
        }
        // A file from before, with a place in the list for the line's end,
        // opens with its kerning where it was set.
        let new = set("AB\nCDE", vec![(1, -1.0), (5, 5.0)]).0.to_svg().unwrap();
        assert!(new.contains("dx=\"0 -1 0 0 5\""), "{new}");
        assert_eq!(kerning_in_place(&new), None);
        let old = new.replace("dx=\"0 -1 0 0 5\"", "dx=\"0 -1 0 0 0 5\"");
        assert_eq!(kerning_in_place(&old).as_deref(), Some(new.as_str()));
        let (a, b) = [&new, &old].map(|x| Document::from_svg(x, "t", None).unwrap()).into();
        assert!((svg::shapes_bounds(&a.shapes).width() - svg::shapes_bounds(&b.shapes).width()).abs() < 1e-6);
        assert_eq!(b.lettering(0).unwrap().kern, vec![(1, -1.0), (5, 5.0)]);
        // A list that something else wrote is left alone, as is one line's.
        assert_eq!(kerning_in_place(&new.replace("dx=\"0 -1 0 0 5\"", "dx=\"0 3\"")), None);
        assert_eq!(kerning_in_place(&set("AB", vec![(1, 2.0)]).0.to_svg().unwrap()), None);
    }

    /// An id as Illustrator writes it back: `=` and `%` escaped.
    fn illustrator_id(id: &str) -> String {
        id.replace('%', "_x25_").replace('=', "_x3D_")
    }

    #[test]
    fn text_settings_round_trip_through_an_id() {
        let spec = TextSpec {
            text: "Camp_Fire 2026\nHi; #1 ✓".into(),
            font: "Helvetica Neue".into(),
            size_mm: 7.5,
            spacing_mm: 0.4,
            arc_mm: 30.0,
            bold: true,
            align: Align::Left,
            h_scale: 90.0,
            case: Case::Upper,
            kern: vec![(2, -0.3)],
            kind: Kind::Fill,
            ..TextSpec::default()
        };
        let id = format!("text_camp_satin_w=2_{}", spec.id_tokens().join("_"));
        for id in [id.clone(), illustrator_id(&id)] {
            assert!(has_type_tokens(&id), "{id}");
            let back = TextSpec::from_id(&id, [1, 2, 3], Kind::Fill).unwrap();
            assert_eq!(back.text, spec.text);
            assert_eq!(back.font, spec.font);
            assert_eq!(back.size_mm, 7.5);
            assert_eq!(back.spacing_mm, 0.4);
            assert_eq!(back.arc_mm, 30.0);
            assert!(back.bold);
            assert_eq!(back.align, Align::Left);
            assert_eq!(back.h_scale, 90.0);
            assert_eq!(back.case, Case::Upper);
            assert_eq!(back.kern, vec![(2, -0.3)]);
            // The stitch settings in the same id are untouched by it.
            let p = crate::params::Params::parse(&id);
            assert_eq!(p.kind, Some(Kind::Satin));
            assert_eq!(p.width, Some(2.0));
        }
    }

    #[test]
    fn saved_text_records_itself_in_its_id() {
        let mut d = Document::empty();
        d.add_lettering(
            &TextSpec {
                text: "CAMP".into(),
                ..TextSpec::default()
            },
            (0.0, 0.0),
        )
        .unwrap();
        let out = d.to_svg().unwrap();
        assert!(out.contains("txt=CAMP"), "{out}");
        assert!(out.contains("type=font"), "{out}");
    }

    #[test]
    fn live_text_back_from_illustrator_is_text_again() {
        // ZigZag text as Illustrator writes it out: the record in the id,
        // `data-tl-lettering` gone, its own transform and font attributes.
        let spec = TextSpec {
            text: "CAMP".into(),
            size_mm: 10.0,
            kind: Kind::Satin,
            ..TextSpec::default()
        };
        let id = illustrator_id(&format!(
            "text_CAMP_satin_s=0.3_{}",
            spec.id_tokens().join("_")
        ));
        let svg = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100"><g id="tl-lettering-1"><text id="{id}" transform="matrix(1 0 0 1 30 50)" font-family="{}" font-size="14" fill="#123456">CAMP</text></g><circle id="dot" cx="80" cy="80" r="5" fill="red"/></svg>"##,
            spec.font
        );
        let d = Document::from_svg(&svg, "t", None).unwrap();
        let i = (0..d.shapes.len())
            .find(|&i| d.lettering(i).is_some())
            .expect("the text is text");
        let back = d.lettering(i).unwrap();
        assert_eq!(back.text, "CAMP");
        assert_eq!(back.size_mm, 10.0);
        assert_eq!(d.shapes[i].params.kind, Some(Kind::Satin));
        assert_eq!(d.shapes[i].params.spacing, Some(0.3));
        assert_eq!(d.shapes[i].color, [0x12, 0x34, 0x56]);
        assert_eq!(i, 0, "keeps its place in the sewing order");
        assert!(d.xml.contains("data-tl-lettering"), "ZigZag's own text now");
        assert_eq!(
            d.xml.matches("id=\"tl-lettering-").count(),
            1,
            "the emptied group is gone, only the new one is left: {}",
            d.xml
        );
        // Its cap height is what was recorded (10 mm, design units ×10).
        let b = svg::shapes_bounds(&d.shapes[i..=i]);
        assert!((b.height() - 100.0).abs() < 15.0, "{b:?}");
    }

    #[test]
    fn a_route_on_live_text_back_from_illustrator_isnt_rotated_twice() {
        // The route is already in the hoop's mm; the rotation that turns the
        // text into place mustn't carry it round again.
        let spec = TextSpec { text: "CAMP".into(), size_mm: 10.0, kind: Kind::Satin, ..TextSpec::default() };
        let id = illustrator_id(&format!("text_CAMP_satin_via=10:20+20:20_{}", spec.id_tokens().join("_")));
        let svg = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100"><text id="{id}" transform="matrix(0 1 -1 0 30 50)" font-family="{}" font-size="14" fill="#123456">CAMP</text></svg>"##,
            spec.font
        );
        let d = Document::from_svg(&svg, "t", None).unwrap();
        let i = (0..d.shapes.len()).find(|&i| d.lettering(i).is_some()).expect("the text is text");
        assert_eq!(d.shapes[i].params.via, Some(vec![crate::params::LinePoint::corner(10.0, 20.0), crate::params::LinePoint::corner(20.0, 20.0)]));
    }

    /// Oswald "success", satin at 20 mm, with `link`, planned: its cuts,
    /// and the hops between letters made without one (mm), and how many
    /// stretches of travel show on top.
    fn linked_success(link: Option<(crate::params::Link, f64)>) -> (usize, Vec<f64>, usize) {
        let mut d = Document::empty();
        let spec = TextSpec { text: "success".into(), font: "Oswald".into(), size_mm: 20.0, kind: Kind::Satin, link, ..TextSpec::default() };
        d.add_lettering(&spec, (0.0, 0.0)).unwrap();
        let des = d.plan();
        let hops = des
            .blocks
            .iter()
            .flat_map(|b| b.runs.windows(2))
            .filter(|w| !w[1].trim_before)
            .filter_map(|w| Some(w[0].pts.last()?.dist(*w[1].pts.first()?) / 10.0))
            .filter(|&mm| mm > 1.0)
            .collect();
        let shows = crate::checks::exposed_travel(&des)
            .iter()
            .filter(|e| e.rows >= crate::checks::EXPOSED_ROWS)
            .count();
        (des.trim_count(), hops, shows)
    }

    #[test]
    fn linked_letters_go_on_from_one_to_the_next_uncut() {
        // Oswald's "success" at 20 mm: a cut after each letter but the u
        // (6), and the u's own. Linked at 3 mm with a jump, each letter is
        // finished beside the next and jumps to it, no jump longer than the
        // link; the u's own cut stays; nothing shows on top for it.
        let (cuts, hops, shows) = linked_success(None);
        assert_eq!((cuts, hops.len(), shows), (6, 0, 0));
        let (cuts, hops, shows) = linked_success(Some((crate::params::Link::Jump, 3.0)));
        assert!(cuts <= 1, "{cuts} cuts");
        assert!(hops.len() >= 5 && hops.iter().all(|&h| h <= 3.0), "{hops:?}");
        assert_eq!(shows, 0);
        // A run sews the way across, with no jump.
        let (cuts, hops, _) = linked_success(Some((crate::params::Link::Run, 3.0)));
        assert!(cuts <= 1 && hops.is_empty(), "{cuts} cuts, {hops:?}");
        // Linked no further than the letters come: as unlinked.
        let (cuts, hops, _) = linked_success(Some((crate::params::Link::Jump, 0.5)));
        assert_eq!((cuts, hops.len()), (6, 0));
    }

    #[test]
    fn a_letter_set_to_cut_stays_cut_in_a_linked_text() {
        // The Sequence panel's word wins: "success" linked, its first
        // letter set to be cut after.
        let mut d = Document::empty();
        let spec = TextSpec {
            text: "success".into(),
            font: "Oswald".into(),
            size_mm: 20.0,
            kind: Kind::Satin,
            link: Some((crate::params::Link::Jump, 3.0)),
            ..TextSpec::default()
        };
        let i = d.add_lettering(&spec, (0.0, 0.0)).unwrap();
        let linked = d.plan().trim_count();
        d.shapes[i].params.letters = Some(vec![(0, crate::params::Link::Trim)]);
        assert_eq!(d.plan().trim_count(), linked + 1);
        // Setting an explicit Jump on a letter still allows Link Letters to split
        // the preceding column to finish beside the next letter.
        d.shapes[i].params.letters = Some(vec![(0, crate::params::Link::Jump)]);
        assert!(d.plan().trim_count() <= linked);
    }

    #[test]
    fn link_letters_split_underlay_stays_covered_with_bounded_travel_stitches() {
        // Closed-ring + curved letters ("COLO" in Oswald at 22 mm) linked with
        // a jump must link across letters without exposing visible travel or
        // adding internal trims.
        let mut unlinked = Document::empty();
        let unlinked_spec = TextSpec {
            text: "COLO".into(),
            font: "Oswald".into(),
            size_mm: 22.0,
            kind: Kind::Satin,
            link: None,
            ..TextSpec::default()
        };
        unlinked.add_lettering(&unlinked_spec, (0.0, 0.0)).unwrap();
        let unlinked_trims = unlinked.plan().trim_count();

        let mut d = Document::empty();
        let spec = TextSpec {
            link: Some((crate::params::Link::Jump, 6.0)),
            ..unlinked_spec
        };
        let i = d.add_lettering(&spec, (0.0, 0.0)).unwrap();
        let plan = d.plan();
        assert!(
            plan.trim_count() == 0 && unlinked_trims >= 3,
            "expected linked trims 0 (got {}), unlinked {unlinked_trims}",
            plan.trim_count()
        );
        let (_, _, shows) = linked_success(Some((crate::params::Link::Jump, 3.0)));
        assert_eq!(shows, 0);
        // Personalising a template with per-letter overrides must clear stale letter overrides.
        d.shapes[i].params.letters = Some(vec![(0, crate::params::Link::Trim)]);
        let (named, ni) = d.with_name(i, "AMY").unwrap();
        assert!(named.shapes[ni].params.letters.is_none());
    }

    #[test]
    fn link_letters_is_kept_with_the_text() {
        let mut d = Document::empty();
        let spec = TextSpec { text: "Hi".into(), link: Some((crate::params::Link::Run, 2.5)), ..TextSpec::default() };
        let i = d.add_lettering(&spec, (0.0, 0.0)).unwrap();
        assert_eq!(d.lettering(i).unwrap().link, Some((crate::params::Link::Run, 2.5)));
        let back = Document::from_svg(&d.to_svg().unwrap(), "t", None).unwrap();
        let j = (0..back.shapes.len()).find(|&j| back.lettering(j).is_some()).unwrap();
        assert_eq!(back.lettering(j).unwrap().link, Some((crate::params::Link::Run, 2.5)));
        // Off is not written at all.
        let plain = TextSpec { text: "Hi".into(), ..TextSpec::default() };
        assert!(!plain.data_attr().contains("link="));
        assert_eq!(crate::params::Link::parse_link("t3"), None);
        assert_eq!(crate::params::Link::parse_link("j0"), None);
        assert_eq!(crate::params::Link::parse_link("j99"), Some((crate::params::Link::Jump, 20.0)));
    }

    /// The `measured` totals of the letter `c` in `font`, satin at 20 mm.
    fn measured_in(font: &str, c: char) -> crate::design::measure::Lettered {
        let mut d = Document::empty();
        let spec = TextSpec { text: c.to_string(), font: font.into(), size_mm: 20.0, kind: Kind::Satin, ..TextSpec::default() };
        d.add_lettering(&spec, (0.0, 0.0)).unwrap();
        crate::design::measure::measured(&d.shapes, &[], &d.plan_options())
    }

    #[test]
    fn a_column_between_flat_edges_starts_square_across_them() {
        // A t's stem and an N's stroke end on flat edges. They were sewn
        // between points found a little way in from those edges, the rows
        // fanning from them at a slant (Bebas Neue t: 2 pointed ends, lean
        // 5, 8 skewed rows; Righteous N: 5 pointed, lean 10, 21 skewed).
        let l = measured_in("Bebas Neue", 't');
        assert!(l.pointed == 0 && l.skewed == 0 && l.lean <= 1, "t: {l:?}");
        let l = measured_in("Righteous", 'N');
        assert!(l.pointed <= 1 && l.skewed == 0 && l.lean <= 3, "N: {l:?}");
        for l in [measured_in("Bebas Neue", 't'), measured_in("Righteous", 'N')] {
            assert!(l.astray == 0 && l.outside == 0 && l.bare == 0, "{l:?}");
        }
    }

    /// The `measured` totals of the letters in `letters` set one at a time
    /// in `font`, satin at 20 mm: crowded needle points, stitches off the
    /// shape, needle points outside it, cloth left bare (hundredths of a
    /// square mm) and column ends that come to a point.
    fn alphabet(font: &str, letters: &str) -> [usize; 5] {
        let mut sum = [0; 5];
        for c in letters.chars() {
            let mut d = Document::empty();
            let spec = TextSpec { text: c.to_string(), font: font.into(), size_mm: 20.0, kind: Kind::Satin, ..TextSpec::default() };
            d.add_lettering(&spec, (0.0, 0.0)).unwrap();
            let l = crate::design::measure::measured(&d.shapes, &[], &d.plan_options());
            for (s, v) in sum.iter_mut().zip([l.crowded, l.astray, l.outside, l.bare, l.pointed]) {
                *s += v;
            }
        }
        sum
    }

    #[test]
    fn flat_ended_columns_leave_letters_no_worse() {
        // Letters that end flat (an i, a j, a u, a t, an H, a V) in Bebas
        // Neue, as they came out before columns could end flat where a
        // letter has no cut to end at: 14 crowded needle points, none
        // astray, outside or bare, 10 pointed ends. Nothing more of
        // astray, outside or bare, fewer pointed ends, and the crowded
        // points a couple more at most.
        let [crowded, astray, outside, bare, pointed] = alphabet("Bebas Neue", "iujtHV");
        assert!(crowded <= 14 + 3, "{crowded} crowded");
        assert!(astray == 0 && outside == 0 && bare == 0, "astray {astray}, outside {outside}, bare {bare}");
        assert!(pointed < 10, "{pointed} pointed ends");
    }

    #[test]
    fn flat_ended_columns_are_kept_only_where_nothing_is_worse() {
        // Where a piece could end flat but its columns then heap more
        // needle points or lean more (Oswald's t and k, Righteous's n and
        // y: ended flat, 12 crowded points become 24 and 2 become 10), the
        // columns between points stand.
        let [crowded, astray, outside, bare, _] = alphabet("Oswald", "tkc");
        assert!(crowded <= 12, "Oswald t k c: {crowded} crowded");
        assert!(astray == 0 && outside == 0 && bare == 0, "astray {astray}, outside {outside}, bare {bare}");
        let [crowded, astray, outside, bare, _] = alphabet("Righteous", "ny");
        assert!(crowded <= 2, "Righteous n y: {crowded} crowded");
        assert!(astray == 0 && outside == 0 && bare == 0, "astray {astray}, outside {outside}, bare {bare}");
    }

    #[test]
    fn a_stem_is_one_column_with_the_stroke_that_leaves_it_carried_into_it() {
        // Where an arch or an arm leaves the side of a stem it's cut along
        // the stem's side, the stem one straight column and the stroke
        // ended against it, square and carried on into it: not at the
        // neck of the arch, the stem's stitches fanning round the notch and
        // the arch's last ones with them. Oswald's h: 10 crowded needle
        // points before, 7 after; its r: stitches 25 degrees from square
        // before, 13 after, a pointed end and 2 seams gone. (Righteous's m
        // carried into its stems crowded less but seamed and skewed more:
        // it stays as it was, 0 seams and a skewed stitch.)
        let h = measured_in("Oswald", 'h');
        assert!(h.crowded <= 7, "Oswald h: {} crowded", h.crowded);
        let r = measured_in("Oswald", 'r');
        assert!(r.lean <= 14, "Oswald r: {} lean", r.lean);
        assert!(r.pointed == 0 && r.seams == 0, "Oswald r: {} pointed, {} seams", r.pointed, r.seams);
        let m = measured_in("Righteous", 'm');
        assert!(m.seams == 0 && m.skewed <= 1, "Righteous m: {} seams, {} skewed", m.seams, m.skewed);
        for l in [&h, &r, &m] {
            assert!(l.astray == 0 && l.outside == 0 && l.bare == 0, "{l:?}");
        }
    }

    #[test]
    fn outlines_convert_back_to_text() {
        let mut d = Document::empty();
        let i = d
            .add_lettering(
                &TextSpec {
                    text: "HIKE".into(),
                    ..TextSpec::default()
                },
                (5.0, -3.0),
            )
            .unwrap();
        d.shapes[i].params.angle = Some(30.0);
        let j = d.expand_lettering(i).unwrap();
        assert!(d.records_text(j), "the outlines remember the text");
        // Still remembered after a save and reopen.
        let mut d = Document::from_svg(&d.to_svg().unwrap(), "t", None).unwrap();
        let j = (0..d.shapes.len()).find(|&k| d.records_text(k)).unwrap();
        assert!(d.lettering(j).is_none());
        let before = svg::shapes_bounds(&d.shapes[j..=j]);
        let k = d.restore_lettering(j).unwrap();
        let back = d.lettering(k).expect("text again");
        assert_eq!(back.text, "HIKE");
        assert_eq!(d.shapes[k].params.angle, Some(30.0), "stitch settings kept");
        assert_eq!(d.shapes.len(), 1);
        let after = svg::shapes_bounds(&d.shapes[k..=k]);
        assert!(
            (after.center() - before.center()).len() < 3.0,
            "{before:?} {after:?}"
        );
        assert!((after.width() - before.width()).abs() < 3.0);
    }

    #[test]
    fn illustrator_outlines_of_our_text_convert_back_to_one_text() {
        // Illustrator's Create Outlines: a group named like the text, one
        // path per letter.
        let spec = TextSpec {
            text: "AB".into(),
            ..TextSpec::default()
        };
        let gid = illustrator_id(&format!("text_AB_fill_{}", spec.id_tokens().join("_")));
        let svg = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100"><g id="{gid}"><path d="M10 10H20V30H10Z" fill="#000"/><path d="M25 10H35V30H25Z" fill="#000"/></g></svg>"##
        );
        let mut d = Document::from_svg(&svg, "t", None).unwrap();
        assert_eq!(d.shapes.len(), 2);
        assert!(d.records_text(0) && d.records_text(1));
        let k = d.restore_lettering(1).unwrap();
        assert_eq!(d.shapes.len(), 1, "both letters became one text");
        assert_eq!(d.lettering(k).unwrap().text, "AB");
        assert_eq!(d.shapes[k].params.kind.unwrap_or(Kind::Fill), Kind::Fill);
        assert!(!d.xml.contains(&gid), "the empty group went too");
    }

    /// A font that draws its letters in overlapping pieces: each letter's
    /// outlines are the one shape it looks like, with no holes where the
    /// pieces lie over each other, and it's sewn as the text was.
    #[test]
    fn outlines_of_letters_drawn_in_pieces_have_no_holes_in_them() {
        let spec = TextSpec { text: "AeXt".into(), font: "Fredoka".into(), size_mm: 22.0, ..TextSpec::default() };
        let mut d = Document::empty();
        let i = d.add_lettering(&spec, (0.0, 0.0)).unwrap();
        let area = |d: &Document, k: usize| {
            let Geometry::Fill { rings, rule } = &d.shapes[k].geometry else { panic!() };
            crate::boolean::normalize(rings, *rule).iter().map(|r| crate::boolean::ring_area(r)).sum::<f64>().abs()
        };
        let was = area(&d, i);
        let columns = crate::design::satin_columns_found(&d.shapes[i]);
        assert!(columns.1.is_empty(), "sewn as satin, all of it");
        let mut whole = d.clone();
        let j = whole.expand_lettering(i).unwrap();
        assert!((area(&whole, j) - was).abs() < was * 0.005, "{} of {was}", area(&whole, j));
        let (made, groups) = d.expand_by_letter(i).unwrap();
        assert_eq!((made.len(), groups.len()), (4, 1), "a shape each");
        assert!((made.iter().map(|&k| area(&d, k)).sum::<f64>() - was).abs() < was * 0.005);
        for &k in &made {
            assert!(crate::design::satin_columns_found(&d.shapes[k]).1.is_empty(), "{}", d.shapes[k].id);
        }
        // Letters that run into each other are still a shape each, and an i
        // keeps its dot.
        let spec = TextSpec { text: "help i".into(), font: "Dancing Script".into(), size_mm: 22.0, ..TextSpec::default() };
        let mut d = Document::empty();
        let i = d.add_lettering(&spec, (0.0, 0.0)).unwrap();
        let was = area(&d, i);
        let mut whole = d.clone();
        let j = whole.expand_lettering(i).unwrap();
        assert!((area(&whole, j) - was).abs() < was * 0.005, "{} of {was}", area(&whole, j));
        assert_eq!(d.expand_by_letter(i).unwrap().0.len(), 5);
    }

    #[test]
    fn outlines_keep_their_thread_and_leave_other_objects_settings_alone() {
        let mut d = Document::empty();
        let blue = [0x33, 0x66, 0x99];
        let spec = TextSpec { text: "A".into(), color: blue, ..TextSpec::default() };
        let i = d.add_lettering(&spec, (0.0, 0.0)).unwrap();
        let other = d.add_lettering(&spec, (30.0, 0.0)).unwrap();
        // (Set, and not written into the file yet.)
        d.shapes[other].params.kind = Some(Kind::Applique);
        d.expand_lettering(i).unwrap();
        let back = Document::from_svg(&d.to_svg().unwrap(), "t", None).unwrap();
        for d in [&d, &back] {
            assert!(d.shapes.iter().all(|s| s.color == blue), "{:?}", d.shapes.iter().map(|s| s.color).collect::<Vec<_>>());
            assert!(d.shapes.iter().any(|s| s.params.kind == Some(Kind::Applique)));
        }
    }

    #[test]
    fn create_outlines_makes_a_plain_shape_with_the_same_stitches() {
        let mut d = Document::empty();
        let i = d
            .add_lettering(
                &TextSpec {
                    text: "AB".into(),
                    ..TextSpec::default()
                },
                (0.0, 0.0),
            )
            .unwrap();
        let before = svg::shapes_bounds(&d.shapes[i..=i]);
        let j = d.expand_lettering(i).unwrap();
        assert!(d.lettering(j).is_none(), "no longer text");
        assert_eq!(d.shapes.len(), 1);
        assert_eq!(d.shapes[j].params.kind, Some(Kind::Satin));
        let after = svg::shapes_bounds(&d.shapes[j..=j]);
        assert!(
            (after.width() - before.width()).abs() < 3.0
                && (after.height() - before.height()).abs() < 3.0,
            "{before:?} vs {after:?}"
        );
        assert!(d.edit_path(j).is_ok(), "editable point by point now");
    }

    /// Its outlines are sewn where the text was, in a design put in
    /// another order than its file's too; and what's made from a letter
    /// isn't one of the letters, to go back to text with them.
    #[test]
    fn outlines_are_sewn_where_the_text_was() {
        let mut d = Document::from_svg(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="80mm" height="80mm" viewBox="0 0 80 80"><rect id="back_fill" x="5" y="5" width="70" height="70" fill="#eee"/><rect id="dot_fill" x="50" y="50" width="8" height="8" fill="#00aa00"/></svg>"##,
            "t",
            None,
        )
        .unwrap();
        let spec = TextSpec { text: "HI".into(), ..TextSpec::default() };
        let i = d.add_lettering(&spec, (0.0, 0.0)).unwrap();
        let text = d.shapes.remove(i);
        d.shapes.insert(1, text);
        d.sync().unwrap();
        let places = |d: &Document| -> Vec<bool> {
            d.shapes.iter().map(|s| ["back", "dot"].contains(&svg::name_words(&s.label)[0].as_str())).collect()
        };
        assert_eq!(places(&d), [true, false, true]);
        let mut one = d.clone();
        assert_eq!(one.expand_lettering(1).unwrap(), 1);
        assert_eq!(places(&one), [true, false, true]);
        let again = Document::from_svg(&one.to_svg().unwrap(), "t", None).unwrap();
        assert_eq!(places(&again), [true, false, true]);
        let (letters, groups) = d.separate_letters(1).unwrap();
        assert_eq!((letters, groups.len()), (vec![1, 2], 1));
        let made = d.offset_path(&[2], 10.0).unwrap();
        assert_eq!(made, [2]);
        assert!(!d.shapes[2].groups.contains(&groups[0]) && d.shapes[3].groups.contains(&groups[0]));
        let again = Document::from_svg(&d.to_svg().unwrap(), "t", None).unwrap();
        assert_eq!(places(&again), [true, false, false, false, true]);
    }

    #[test]
    fn text_is_edited_point_by_point_like_any_shape() {
        let mut d = Document::empty();
        let i = d
            .add_lettering(
                &TextSpec {
                    text: "AB".into(),
                    ..TextSpec::default()
                },
                (0.0, 0.0),
            )
            .unwrap();
        // Its outline reads as a path; writing one back turns it into plain paths.
        let path = d.edit_path(i).unwrap();
        assert!(path.len() >= 2, "two letters, several rings");
        let before = svg::shapes_bounds(&d.shapes);
        let moved = crate::bezier::transform(&path, crate::geom::translation(P::new(0.0, -50.0)));
        d.set_path(i, &moved).unwrap();
        assert_eq!(d.shapes.len(), 1);
        assert!(d.lettering(0).is_none(), "plain paths now");
        let b = svg::shapes_bounds(&d.shapes);
        assert!(
            (b.min.y - (before.min.y - 50.0)).abs() < 1.0,
            "moved up 5 mm: {before:?} -> {b:?}"
        );
        assert_eq!(d.shapes[0].params.kind, Some(Kind::Satin));
        // Simplify and Pathfinder work on text too.
        let mut e = Document::empty();
        let t = e
            .add_lettering(
                &TextSpec {
                    text: "O".into(),
                    ..TextSpec::default()
                },
                (0.0, 0.0),
            )
            .unwrap();
        let sq = e
            .add_drawing(
                &[
                    P::new(-10.0, -10.0),
                    P::new(80.0, -10.0),
                    P::new(80.0, 80.0),
                    P::new(-10.0, 80.0),
                ],
                true,
                [0, 0, 0],
                Kind::Fill,
            )
            .unwrap();
        e.pathfinder(&[t, sq], crate::boolean::PathOp::Unite)
            .unwrap();
        assert_eq!(e.shapes.len(), 1);
        assert!(e.lettering(0).is_none());
    }

    #[test]
    fn straight_lettering_has_requested_cap_height_and_round_trips() {
        let mut d = Document::empty();
        let spec = TextSpec {
            text: "HAT".into(),
            size_mm: 10.0,
            ..TextSpec::default()
        };
        let i = d.add_lettering(&spec, (0.0, -10.0)).unwrap();
        let b = svg::shapes_bounds(&d.shapes[i..=i]);
        assert!(
            (b.height() - 100.0).abs() < 4.0,
            "10 mm caps: {}",
            b.height()
        );
        assert!(
            (b.center().y + 100.0).abs() < 4.0,
            "centered at y = -10 mm: {}",
            b.center().y
        );
        assert_eq!(d.shapes[i].params.kind, Some(Kind::Satin));
        let back = d.lettering(i).unwrap();
        assert_eq!(back.text, "HAT");
        assert_eq!(back.size_mm, 10.0);
        assert_eq!(back.font, spec.font);

        // Saved and reopened, it's still editable lettering with its stitch type.
        let saved = d.to_svg().unwrap();
        assert!(saved.contains(">HAT</tspan></text>"), "{saved}");
        let e = Document::from_svg(&saved, "t", None).unwrap();
        assert!(e.lettering(0).is_some());
        assert_eq!(e.shapes[0].params.kind, Some(Kind::Satin));
    }

    #[test]
    fn lettering_scaled_as_a_shape_says_its_new_height() {
        // Scaled by its handles to twice the size: drawn twice as big, and
        // its settings say so (16 mm), its transform only where it is.
        let mut d = Document::empty();
        let spec = TextSpec {
            text: "ROB".into(),
            size_mm: 8.0,
            ..TextSpec::default()
        };
        let i = d.add_lettering(&spec, (0.0, 0.0)).unwrap();
        let bounds = |d: &Document| svg::shapes_bounds(&d.shapes[i..=i]);
        let b = bounds(&d);
        let c = b.center();
        let about = |k: f64, kx: f64| -> Affine {
            affine_mul(
                crate::geom::translation(c),
                affine_mul(
                    [kx, 0.0, 0.0, k, 0.0, 0.0],
                    crate::geom::translation(P::new(-c.x, -c.y)),
                ),
            )
        };
        d.transform(&[i], about(2.0, 2.0)).unwrap();
        let got = d.lettering(i).unwrap();
        assert!((got.size_mm - 16.0).abs() < 0.05, "{}", got.size_mm);
        assert!((got.spacing_mm - spec.spacing_mm * 2.0).abs() < 0.01);
        assert!((got.h_scale - 100.0).abs() < 0.1);
        let b2 = bounds(&d);
        assert!(
            (b2.width() / b.width() - 2.0).abs() < 0.02,
            "{} {}",
            b.width(),
            b2.width()
        );
        assert!((b2.height() / b.height() - 2.0).abs() < 0.02);
        assert!(b2.center().dist(c) < 1.0);
        // Stretched across only: as wide again and a half, the same height.
        d.transform(&[i], about(1.0, 1.5)).unwrap();
        let got = d.lettering(i).unwrap();
        assert!((got.size_mm - 16.0).abs() < 0.05, "{}", got.size_mm);
        assert!((got.h_scale - 150.0).abs() < 0.2, "{}", got.h_scale);
        let b3 = bounds(&d);
        assert!((b3.width() / b2.width() - 1.5).abs() < 0.03);
        assert!((b3.height() / b2.height() - 1.0).abs() < 0.02);
        // And it's still where it was.
        assert!(b3.center().dist(c) < 1.0);
    }

    #[test]
    fn scaled_lettering_can_be_edited_and_moved_and_edited_again() {
        // The glyph scale and where the lettering has been put are one
        // transform on the element; an edit takes them apart again. (It
        // wrote two transforms, which no longer parsed.)
        let mut d = Document::empty();
        let mut spec = TextSpec {
            text: "CAMP".into(),
            size_mm: 10.0,
            ..TextSpec::default()
        };
        let i = d.add_lettering(&spec, (0.0, 0.0)).unwrap();
        let size = |d: &Document, i: usize| {
            let b = svg::shapes_bounds(&d.shapes[i..=i]);
            (b.width(), b.height(), b.center())
        };
        let (w, h, _) = size(&d, i);
        spec.h_scale = 150.0;
        d.set_lettering(i, &spec).unwrap();
        let (w1, h1, _) = size(&d, i);
        assert!((w1 / w - 1.5).abs() < 0.02 && (h1 / h - 1.0).abs() < 0.02);
        // Edited again: still once and a half as wide, not more.
        spec.text = "CAMP".into();
        spec.color = [0, 170, 0];
        d.set_lettering(i, &spec).unwrap();
        let (w2, h2, _) = size(&d, i);
        assert!((w2 - w1).abs() < 1.0 && (h2 - h1).abs() < 1.0, "{w1} {w2}");
        // Moved (the move and the scale become one matrix), then edited:
        // it stays where it was moved to, at the scale it's set to.
        d.transform(&[i], crate::geom::translation(P::new(200.0, -100.0)))
            .unwrap();
        let (_, _, c) = size(&d, i);
        spec.v_scale = 50.0;
        d.set_lettering(i, &spec).unwrap();
        let (w3, h3, c3) = size(&d, i);
        assert!((w3 - w1).abs() < 1.0, "{w1} {w3}");
        assert!((h3 / h - 0.5).abs() < 0.03, "{h} {h3}");
        assert!((c3.x - c.x).abs() < 2.0, "{c:?} {c3:?}");
        // And back to no scale at all.
        spec.h_scale = 100.0;
        spec.v_scale = 100.0;
        d.set_lettering(i, &spec).unwrap();
        let (w4, h4, c4) = size(&d, i);
        assert!((w4 - w).abs() < 1.0 && (h4 - h).abs() < 1.0);
        assert!((c4.x - c.x).abs() < 2.0, "{c:?} {c4:?}");
        // Saved and opened again, it's the same.
        let saved = d.to_svg().unwrap();
        let e = Document::from_svg(&saved, "t", None).unwrap();
        assert!(e.lettering(0).is_some());
    }

    #[test]
    fn editing_keeps_position_and_arcs_bend_the_baseline() {
        let mut d = Document::empty();
        let spec = TextSpec {
            text: "ABC".into(),
            size_mm: 6.0,
            ..TextSpec::default()
        };
        let i = d.add_lettering(&spec, (5.0, 5.0)).unwrap();
        d.transform(&[i], crate::geom::translation(P::new(100.0, 0.0)))
            .unwrap();
        let before = svg::shapes_bounds(&d.shapes[i..=i]);
        let wide = TextSpec {
            text: "ABCDEF".into(),
            ..spec.clone()
        };
        d.set_lettering(i, &wide).unwrap();
        let after = svg::shapes_bounds(&d.shapes[i..=i]);
        assert!(after.width() > before.width() * 1.6);
        assert!(
            (after.center().x - before.center().x).abs() < 3.0,
            "stays centered where it was moved"
        );
        assert_eq!(d.lettering(i).unwrap().text, "ABCDEF");

        let flat_h = after.height();
        let arched = TextSpec {
            arc_mm: 20.0,
            ..wide.clone()
        };
        d.set_lettering(i, &arched).unwrap();
        let arc_b = svg::shapes_bounds(&d.shapes[i..=i]);
        assert!(
            arc_b.height() > flat_h * 1.3,
            "arched text is taller: {} vs {flat_h}",
            arc_b.height()
        );
        let mut e = Document::empty();
        let k = e
            .add_lettering(
                &TextSpec {
                    arc_mm: -20.0,
                    ..spec.clone()
                },
                (0.0, 30.0),
            )
            .unwrap();
        let c = svg::shapes_bounds(&e.shapes[k..=k]).center();
        assert!(
            c.dist(P::new(0.0, 300.0)) < 1.5,
            "arched lettering is centered where asked: {c:?}"
        );
        assert_eq!(d.lettering(i).unwrap().arc_mm, 20.0);
        let n_paths = d.to_svg().unwrap().matches("tl-arc-").count();
        let again = TextSpec {
            arc_mm: -20.0,
            ..wide
        };
        d.set_lettering(i, &again).unwrap();
        assert_eq!(
            d.to_svg().unwrap().matches("tl-arc-").count(),
            n_paths,
            "arc path replaced, not duplicated"
        );
    }

    #[test]
    fn incremental_set_lettering_matches_full_import_and_respects_style() {
        // (a) Plain document without <style>/<defs>: incremental set_lettering
        // produces the exact same Shape::geometry and GlyphBoxes as a fresh
        // Document::from_svg(&doc.xml, ...).
        let base = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
          <rect id="frame" x="0" y="0" width="100" height="100" fill="#eeeeee"/>
        </svg>"##;
        let mut doc = Document::from_svg(base, "t", None).unwrap();
        let i = doc
            .add_lettering(
                &TextSpec {
                    text: "C".into(),
                    size_mm: 8.0,
                    ..TextSpec::default()
                },
                (0.0, 0.0),
            )
            .unwrap();
        let mut spec = doc.lettering(i).unwrap();
        for (text, arc) in [("CA", 0.0), ("CAMP", 0.0), ("CAMP", 30.0)] {
            spec.text = text.into();
            spec.arc_mm = arc;
            doc.set_lettering(i, &spec).unwrap();
            let id = doc.shapes[i].id.clone();
            assert!(
                doc.text_trees.contains_key(&id),
                "expected incremental path for {text:?} arc={arc}"
            );
            let fresh = Document::from_svg(&doc.xml, "t", None).unwrap();
            assert_eq!(fresh.offset, doc.offset);
            let j = fresh
                .shapes
                .iter()
                .position(|s| s.id == id)
                .expect("lettering present in fresh import");
            match (&doc.shapes[i].geometry, &fresh.shapes[j].geometry) {
                (
                    Geometry::Fill {
                        rings: r1,
                        rule: rule1,
                    },
                    Geometry::Fill {
                        rings: r2,
                        rule: rule2,
                    },
                ) => {
                    assert_eq!(rule1, rule2, "fill rule for {text:?} arc={arc}");
                    assert_eq!(r1, r2, "geometry rings for {text:?} arc={arc}");
                }
                (
                    Geometry::Stroke {
                        lines: l1,
                        width: w1,
                    },
                    Geometry::Stroke {
                        lines: l2,
                        width: w2,
                    },
                ) => {
                    assert_eq!(l1, l2);
                    assert!((w1 - w2).abs() < 1e-9);
                }
                (a, b) => panic!("geometry variant mismatch: {a:?} vs {b:?}"),
            }
            let (carets, boxes) = doc.carets_and_boxes(i);
            assert_eq!(boxes, fresh.glyph_boxes(j), "glyph boxes for {text:?} arc={arc}");
            assert_eq!(carets.at, fresh.carets(j).at, "carets for {text:?} arc={arc}");
        }

        // (b) When <style> is present in the SVG, incremental path is rejected
        // and full import runs so stylesheet rules are respected.
        let styled = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
          <style>text { letter-spacing: 6px; }</style>
          <rect id="frame" x="0" y="0" width="100" height="100" fill="#eeeeee"/>
        </svg>"##;
        let mut sdoc = Document::from_svg(styled, "t", None).unwrap();
        let si = sdoc
            .add_lettering(
                &TextSpec {
                    text: "AB".into(),
                    size_mm: 8.0,
                    ..TextSpec::default()
                },
                (0.0, 0.0),
            )
            .unwrap();
        let mut sspec = sdoc.lettering(si).unwrap();
        sspec.text = "ABCD".into();
        sdoc.set_lettering(si, &sspec).unwrap();
        assert!(
            sdoc.text_trees.is_empty(),
            "style tag must fall back to full import"
        );
        let sfresh = Document::from_svg(&sdoc.xml, "t", None).unwrap();
        let sj = sfresh
            .shapes
            .iter()
            .position(|s| s.id == sdoc.shapes[si].id)
            .unwrap();
        assert_eq!(sdoc.glyph_boxes(si), sfresh.glyph_boxes(sj));
        // Confirm the <style> letter-spacing rule actually widened the text
        // compared to an unstyled document with the same spec.
        let mut udoc = Document::from_svg(base, "t", None).unwrap();
        let ui = udoc.add_lettering(&sspec, (0.0, 0.0)).unwrap();
        let sw = svg::shapes_bounds(&sdoc.shapes[si..=si]).width();
        let uw = svg::shapes_bounds(&udoc.shapes[ui..=ui]).width();
        assert!(
            sw > uw + 30.0,
            "stylesheet letter-spacing should widen text: styled={sw} vs unstyled={uw}"
        );
    }

    #[test]
    fn set_lettering_syncs_single_line_stroke_width_and_unsynced_params() {
        let mut d = Document::empty();
        let mut spec = TextSpec {
            text: "AB".into(),
            font: "Hershey Sans".into(),
            size_mm: 10.0,
            kind: Kind::Satin,
            ..TextSpec::default()
        };
        let i = d.add_lettering(&spec, (0.0, 0.0)).unwrap();
        assert!(d.shapes[i].is_single_line());
        // Mutate in-memory params without calling sync() first, simulating the
        // Studio inspector changing stroke/satin width before typing, then
        // clearing it back to default.
        for (width, text) in [(Some(2.4), "ABC"), (None, "ABCD")] {
            d.shapes[i].params.width = width;
            spec.text = text.into();
            d.set_lettering(i, &spec).unwrap();
            let fresh = Document::from_svg(&d.xml, "t", None).unwrap();
            assert_eq!(d.shapes[i].params, fresh.shapes[i].params);
            match (&d.shapes[i].geometry, &fresh.shapes[i].geometry) {
                (Geometry::Stroke { width: w1, .. }, Geometry::Stroke { width: w2, .. }) => {
                    assert!((w1 - w2).abs() < 1e-9, "stale stroke width: {w1} vs {w2}");
                }
                (a, b) => panic!("expected stroke geometry, got {a:?} vs {b:?}"),
            }
        }
    }

    /// Spaces at a line's end are kept, with their carets, and the letters
    /// are where they'd be without them, however the text is aligned.
    /// (This and the four tests after it are after Ansuman Samal's, PR 54.)
    #[test]
    fn spaces_at_the_end_have_carets_and_leave_the_letters_where_they_were() {
        let made = |text: &str, align: Align| {
            let mut d = Document::empty();
            let spec = TextSpec { text: text.into(), size_mm: 8.0, align, ..TextSpec::default() };
            let i = d.add_lettering(&spec, (0.0, 0.0)).unwrap();
            (d, i)
        };
        for align in [Align::Left, Align::Center, Align::Right] {
            let (plain, pi) = made("HELLO", align);
            let (spaced, si) = made("HELLO    ", align);
            let a = svg::shapes_bounds(&plain.shapes[pi..=pi]);
            let b = svg::shapes_bounds(&spaced.shapes[si..=si]);
            assert!(
                (a.min.x - b.min.x).abs() < 0.5 && (a.max.x - b.max.x).abs() < 0.5,
                "{align:?}: the spaces moved the letters: {a:?} vs {b:?}"
            );
            let c = spaced.carets(si);
            assert_eq!(c.at.len(), 10, "{align:?}");
            assert!(
                c.at.last().unwrap().0.x > b.max.x + 20.0,
                "{align:?}: the last caret is past the spaces: {:?} vs {b:?}",
                c.at.last().unwrap()
            );
        }
    }

    #[test]
    fn typing_spaces_at_the_end_never_moves_a_letter() {
        let line = vec![crate::bezier::SubPath {
            anchors: vec![
                crate::bezier::Anchor::corner(P::new(-400.0, 0.0)),
                crate::bezier::Anchor::corner(P::new(400.0, 0.0)),
            ],
            closed: false,
        }];
        for align in [Align::Center, Align::Right] {
            for (arc_mm, path, path_end) in [
                (0.0, None, None),
                (25.0, None, None),
                (-25.0, None, None),
                (0.0, Some(line.clone()), None),
                (0.0, Some(line.clone()), Some(0.95)),
            ] {
                let mut d = Document::empty();
                let on_path = path.is_some();
                let mut spec = TextSpec {
                    text: "WAVE".into(),
                    size_mm: 6.0,
                    spacing_mm: 2.0,
                    align,
                    arc_mm,
                    path,
                    path_offset: match (path_end, align) {
                        (Some(_), _) => 0.05,
                        (None, Align::Right) => 1.0,
                        _ => 0.5,
                    },
                    path_end,
                    ..TextSpec::default()
                };
                let i = d.add_lettering(&spec, (0.0, 0.0)).unwrap();
                let before = d.glyph_boxes(i);
                assert_eq!(before.len(), 4);
                for _ in 0..3 {
                    spec.text.push(' ');
                    d.set_lettering(i, &spec).unwrap();
                    let now = d.glyph_boxes(i);
                    for (k, g) in before.iter().enumerate() {
                        assert!(
                            g.left_mid().dist(now[k].left_mid()) < 0.2,
                            "{align:?} arc={arc_mm} path={on_path} end={path_end:?} {:?}: letter {k} moved",
                            spec.text
                        );
                    }
                    assert_eq!(d.carets(i).at.len(), spec.text.chars().count() + 1);
                }
            }
        }
    }

    #[test]
    fn each_line_is_aligned_by_its_letters() {
        let made = |text: &str, align: Align| {
            let mut d = Document::empty();
            let spec = TextSpec {
                text: text.into(),
                size_mm: 8.0,
                leading: 1.4,
                align,
                ..TextSpec::default()
            };
            let i = d.add_lettering(&spec, (0.0, 0.0)).unwrap();
            (svg::shapes_bounds(&d.shapes[i..=i]), d.carets(i).at.len())
        };
        for align in [Align::Center, Align::Right] {
            let (plain, _) = made("AB\nCD", align);
            for (text, carets) in [("AB   \nCD", 9), ("AB\nCD   ", 9), ("AB  \nCD ", 9)] {
                let (spaced, n) = made(text, align);
                assert!(
                    (plain.min.x - spaced.min.x).abs() < 0.5
                        && (plain.max.x - spaced.max.x).abs() < 0.5,
                    "{align:?} {text:?}: {plain:?} vs {spaced:?}"
                );
                assert_eq!(n, carets, "{align:?} {text:?}");
            }
        }
    }

    #[test]
    fn spaces_are_there_after_a_save_and_reopen() {
        for text in ["AB   ", "  A  B", "A   B\n  C  "] {
            let mut d = Document::empty();
            let spec = TextSpec {
                text: text.into(),
                size_mm: 8.0,
                align: Align::Center,
                ..TextSpec::default()
            };
            let i = d.add_lettering(&spec, (0.0, 0.0)).unwrap();
            let saved = d.to_svg().unwrap();
            assert!(saved.contains("xml:space=\"preserve\""), "{saved}");
            let e = Document::from_svg(&saved, "t", None).unwrap();
            assert_eq!(e.lettering(0).unwrap().text, text);
            assert_eq!(e.carets(0).at.len(), text.chars().count() + 1);
            // Every glyph, the spaces too, where it was among the others.
            // (From the first of them: a reopened design is centered again.)
            let (before, after) = (d.glyph_boxes(i), e.glyph_boxes(0));
            assert_eq!(before.len(), after.len(), "{text:?}");
            for (a, b) in before.iter().zip(&after) {
                assert_eq!(a.chars, b.chars, "{text:?}");
                let (da, db) = (
                    a.left_mid() - before[0].left_mid(),
                    b.left_mid() - after[0].left_mid(),
                );
                assert!(da.dist(db) < 0.2, "{text:?}: reopening moved a letter: {da:?} vs {db:?}");
            }
        }
    }

    #[test]
    fn a_carriage_return_is_a_line_end() {
        for (pasted, read) in [("A\rB", "A\nB"), ("A\r\nB", "A\nB"), ("A \r B", "A \n B")] {
            let mut d = Document::empty();
            let spec = TextSpec { text: pasted.into(), ..TextSpec::default() };
            let i = d.add_lettering(&spec, (0.0, 0.0)).unwrap();
            assert_eq!(d.lettering(i).unwrap().text, read);
            // On two lines, as it reads: B is under A, not beside it.
            let g = d.glyph_boxes(i);
            let (a, b) = (g.first().unwrap(), g.last().unwrap());
            assert!(b.left_mid().y > a.left_mid().y + 20.0, "{pasted:?}: {a:?} {b:?}");
            assert_eq!(d.carets(i).at.len(), read.chars().count() + 1);
        }
    }

    /// The width of a space is measured once for a font, size and tracking,
    /// and is the font's: twice the size, twice as wide.
    #[test]
    fn a_space_is_as_wide_as_the_font_makes_it() {
        let spec = TextSpec { spacing_mm: 0.0, ..TextSpec::default() };
        let (a, b) = (spec.space_advance(10.0), spec.space_advance(20.0));
        assert!(a > 1.0, "{a}");
        assert!((b - 2.0 * a).abs() < 0.01, "{a} {b}");
        let tracked = TextSpec { spacing_mm: 1.5, ..spec.clone() };
        assert!((tracked.space_advance(10.0) - (a + 1.5)).abs() < 0.01);
        assert_eq!(spec.space_advance(10.0), a);
    }

    /// An SVG from before spaces were kept, with `text` as it was typed.
    fn from_before_spaces_were_kept(text: &str, align: Align) -> Document {
        let mut d = Document::empty();
        let spec = TextSpec { text: text.into(), size_mm: 8.0, align, ..TextSpec::default() };
        d.add_lettering(&spec, (0.0, 0.0)).unwrap();
        let old = d.to_svg().unwrap().replace(" xml:space=\"preserve\"", "");
        assert!(!old.contains("xml:space"), "{old}");
        Document::from_svg(&old, "t", None).unwrap()
    }

    /// Text from before spaces were kept was drawn with its spaces collapsed.
    /// It's read as it was drawn (so what the Text field shows is what's on
    /// the canvas), and setting it again, its size say, draws it the same:
    /// only spaces typed from now on make it any wider.
    #[test]
    fn older_text_is_read_as_drawn_and_stays_as_it_was() {
        for (typed, drawn) in [
            ("A  B", "A B"),
            ("A  B  C", "A B C"),
            ("  A   B  ", "A B"),
            ("A \t B", "A B"),
            ("AB\nCD", "AB\nCD"),
            ("AB  \nCD", "AB \nCD"),
            ("AB\n  CD", "AB\n CD"),
            ("AB  \n  CD  ", "AB\n CD"),
            ("AB\n\n  CD  ", "AB\n\n CD"),
            ("  AB  \nCD\n  EF  ", "AB \nCD\n EF"),
        ] {
            let mut d = from_before_spaces_were_kept(typed, Align::Left);
            let spec = d.lettering(0).unwrap();
            assert_eq!(spec.text, drawn, "{typed:?}");
            // One glyph for each character of it, as the layout has them.
            let glyphs = |d: &Document| -> Vec<std::ops::Range<usize>> {
                d.glyph_boxes(0).iter().map(|b| b.chars.clone()).collect()
            };
            let each: Vec<_> = drawn
                .chars()
                .enumerate()
                .filter(|(_, c)| *c != '\n')
                .map(|(k, _)| k..k + 1)
                .collect();
            assert_eq!(glyphs(&d), each, "{typed:?}");
            let before = d.glyph_boxes(0);
            // Set again as it is: nothing moves, and its spaces are kept
            // from here on.
            d.set_lettering(0, &spec).unwrap();
            assert!(d.to_svg().unwrap().contains("xml:space=\"preserve\""));
            assert_eq!(d.lettering(0).unwrap().text, drawn);
            assert_eq!(glyphs(&d), each, "{typed:?}");
            for (a, b) in before.iter().zip(d.glyph_boxes(0)) {
                assert!(
                    a.left_mid().dist(b.left_mid()) < 0.2 && a.right_mid().dist(b.right_mid()) < 0.2,
                    "{typed:?}: set again, a letter moved: {a:?} vs {b:?}"
                );
            }
            // A bigger size is only that.
            let width = svg::shapes_bounds(&d.shapes[..=0]).width();
            d.set_lettering(0, &TextSpec { size_mm: 10.0, ..spec.clone() }).unwrap();
            let wider = svg::shapes_bounds(&d.shapes[..=0]).width();
            assert!((wider / width - 1.25).abs() < 0.03, "{typed:?}: {width} -> {wider}");
        }
        // Centered too, a line's letters where they were.
        let mut d = from_before_spaces_were_kept("A  B\nLONGER  LINE", Align::Center);
        let before = d.glyph_boxes(0);
        let spec = d.lettering(0).unwrap();
        assert_eq!(spec.text, "A B\nLONGER LINE");
        d.set_lettering(0, &spec).unwrap();
        for (a, b) in before.iter().zip(d.glyph_boxes(0)) {
            assert!(a.left_mid().dist(b.left_mid()) < 0.2, "{a:?} vs {b:?}");
        }
        // And a space typed now is one more space.
        let wide = TextSpec { text: "A  B\nLONGER LINE".into(), ..spec };
        d.set_lettering(0, &wide).unwrap();
        assert_eq!(d.lettering(0).unwrap().text, "A  B\nLONGER LINE");
        assert_eq!(d.glyph_boxes(0).len(), 15);
    }

    /// The same of your own designs: every text in every `.svg` in the
    /// folder `ZIGZAG_DESIGNS` names, set again as it is, has the glyphs it
    /// had where they were (`cargo test -- --ignored designs_of_your_own`).
    #[test]
    #[ignore]
    fn designs_of_your_own_keep_their_lettering_where_it_was() {
        let dir = std::env::var("ZIGZAG_DESIGNS").expect("ZIGZAG_DESIGNS: a folder of .svg files");
        let (mut designs, mut texts, mut older, mut not_here) = (0, 0, 0, 0);
        let fonts = font_families();
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_none_or(|e| e != "svg") {
                continue;
            }
            let name = path.file_stem().unwrap().to_string_lossy().into_owned();
            let svg = std::fs::read_to_string(&path).unwrap();
            let Ok(mut d) = Document::from_svg(&svg, &name, None) else {
                continue;
            };
            designs += 1;
            let kept = d.xml.contains("xml:space=\"preserve\"");
            let uids: Vec<usize> = (0..d.shapes.len())
                .filter(|&i| d.lettering(i).is_some())
                .map(|i| d.shapes[i].uid)
                .collect();
            for uid in uids {
                let i = d.shapes.iter().position(|s| s.uid == uid).unwrap();
                let spec = d.lettering(i).unwrap();
                // (Set again in a font that isn't here, a text is sized by
                // the font that stands in for it: another matter.)
                if !fonts.iter().any(|f| f.eq_ignore_ascii_case(&spec.font)) {
                    not_here += 1;
                    continue;
                }
                let before = d.glyph_boxes(i);
                if d.set_lettering(i, &spec).is_err() {
                    continue;
                }
                texts += 1;
                older += !kept as usize;
                let i = d.shapes.iter().position(|s| s.uid == uid).unwrap();
                assert_eq!(d.lettering(i).unwrap().text, spec.text, "{name}");
                let after = d.glyph_boxes(i);
                assert_eq!(
                    before.iter().map(|b| b.chars.clone()).collect::<Vec<_>>(),
                    after.iter().map(|b| b.chars.clone()).collect::<Vec<_>>(),
                    "{name}: {:?}",
                    spec.text
                );
                // (A centered or right-aligned line that ended in a space
                // had it counted in its width, and is now where its letters
                // put it: half a space over, or one.)
                let ends_in_space = spec.align != Align::Left
                    && spec.lines().iter().any(|l| l.ends_with(' ') && !l.trim().is_empty());
                for (a, b) in before.iter().zip(&after) {
                    assert!(
                        ends_in_space || a.left_mid().dist(b.left_mid()) < 0.5,
                        "{name}: {:?} moved: {a:?} vs {b:?}",
                        spec.text
                    );
                }
            }
        }
        assert!(designs > 0, "no .svg files in {dir}");
        eprintln!(
            "{designs} designs, {texts} texts set again ({older} in designs from before spaces were kept), {not_here} in fonts that aren't here"
        );
    }

    /// What the thread does after a letter is kept by the letter's place
    /// among the glyphs: older text has the glyphs it had, so each stays on
    /// its letter when the text is set again.
    #[test]
    fn older_texts_letter_links_stay_on_their_letters() {
        let mut d = from_before_spaces_were_kept("A  B  C", Align::Center);
        assert_eq!(d.glyph_boxes(0).len(), 5);
        let links = Some(vec![(2, crate::params::Link::Trim), (4, crate::params::Link::Trim)]);
        d.shapes[0].params.letters = links.clone();
        let spec = d.lettering(0).unwrap();
        d.set_lettering(0, &TextSpec { size_mm: 10.0, ..spec }).unwrap();
        assert_eq!(d.shapes[0].params.letters, links);
        let letter = |d: &Document, glyph: usize| {
            let at = d.glyph_boxes(0)[glyph].chars.start;
            d.lettering(0).unwrap().text.chars().nth(at).unwrap()
        };
        assert_eq!((letter(&d, 2), letter(&d, 4)), ('B', 'C'));
        let e = Document::from_svg(&d.to_svg().unwrap(), "t", None).unwrap();
        assert_eq!(e.shapes[0].params.letters, links);
        assert_eq!((letter(&e, 2), letter(&e, 4)), ('B', 'C'));
    }
}

#[cfg(test)]
mod line_tests {
    use super::*;

    #[test]
    fn separate_letters_restore_after_reopening() {
        let mut d = Document::empty();
        let spec = TextSpec { text: "Hello\nWorld".into(), font: "Oswald".into(), ..Default::default() };
        let i = d.add_lettering(&spec, (0., 0.)).unwrap();
        let (made, groups) = d.separate_letters(i).unwrap();
        assert_eq!(made.len(), 10);
        assert!(d.shapes[made[0]].groups.contains(&groups[0]));
        let mut d = Document::from_svg(&d.to_svg().unwrap(), "again", None).unwrap();
        let j = d.restore_lettering(made[1]).unwrap();
        assert_eq!(d.shapes.len(), 1);
        assert_eq!(d.lettering(j).unwrap().text, spec.text);
    }

    #[test]
    fn multiline_fills_keep_each_letter_together() {
        let trims = |text: &str| {
            let mut d = Document::empty();
            let spec = TextSpec { text: text.into(), font: "Oswald".into(), size_mm: 12., kind: Kind::Fill, ..Default::default() };
            d.add_lettering(&spec, (0., 0.)).unwrap();
            d.plan().trim_count()
        };
        let apart: usize = ["HELLO", "WORLD", "AGAIN"].map(trims).iter().sum();
        let together = trims("HELLO\nWORLD\nAGAIN");
        assert!(together <= apart + 4, "{together} trims, {apart} a line at a time");
    }

    #[test]
    fn multiline_goes_to_its_end_point_once() {
        for kind in [Kind::Satin, Kind::Fill] {
            let mut d = Document::empty();
            let spec = TextSpec { text: "HELLO\nWORLD\nAGAIN".into(), font: "Oswald".into(), size_mm: 12., kind, ..Default::default() };
            let i = d.add_lettering(&spec, (0., 0.)).unwrap();
            d.shapes[i].params.end = Some(0.02);
            let end = crate::design::outline_at(&d.shapes[i].geometry, 0.02).unwrap();
            let plan = d.plan();
            let runs: Vec<_> = plan.blocks.iter().flat_map(|b| &b.runs).collect();
            let there = |r: &crate::design::Run| r.pts.last().unwrap().dist(end) < 1.;
            assert!(there(runs.last().unwrap()), "{kind:?}");
            assert_eq!(runs.iter().filter(|r| there(r)).count(), 1, "{kind:?}");
        }
    }

    #[test]
    fn multiline_sews_in_text_order_even_upside_down() {
        for kind in [Kind::Satin, Kind::Fill] {
            let mut d = Document::empty();
            let spec = TextSpec { text: "HELLO\nWORLD".into(), font: "Oswald".into(), kind, ..Default::default() };
            let i = d.add_lettering(&spec, (0., 0.)).unwrap();
            for sign in [1., -1.] {
                if sign < 0. {
                    d.transform(&[i], crate::geom::rotate_about(P::default(), 180.)).unwrap();
                }
                let plan = d.plan();
                let mut rows: Vec<_> = plan.blocks.iter().flat_map(|b| &b.runs)
                    .flat_map(|r| &r.pts).map(|p| p.y * sign > 0.).collect();
                rows.dedup();
                assert_eq!(rows, [false, true], "{kind:?}, {sign}");
            }
        }
    }
}

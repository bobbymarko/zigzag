//! Design checks: the size and width rules experienced digitizers apply,
//! reported per object so the editor (and agents) can point at the problem.

use crate::design::{Design, PlanOptions, geometry_bounds, satin_rails};
use crate::geom::{Bounds, P, Polyline, polyline_length};
use crate::issue_text::say;
use crate::params::Kind;
use crate::stitch::satin;
use crate::svg::{Geometry, Shape};
use std::cell::OnceCell;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Info,
    Warning,
    Error,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Issue {
    /// Index into the shape list, or `None` for whole-design issues.
    pub shape: Option<usize>,
    pub level: Level,
    pub message: String,
    /// Where on the design it is, when it's one spot (a needle hole
    /// pile-up, a long jump, thread showing): design units, as the
    /// stitches. `None` when it's the whole object or the whole design.
    pub at: Option<P>,
}

/// A number as the messages have it, to so many decimal places.
fn dp(v: f64, places: usize) -> String {
    format!("{v:.places$}")
}

/// What [`machine_issues`] says of needle holes, thick thread and short
/// pieces, in its messages and to find them by (the file checker does).
pub(crate) const SAID_HOLES: &str = "Needle holes bunched";
pub(crate) const SAID_THICK: &str = "Thread piles up";
pub(crate) const SAID_PIECES: &str = "hard to trim";
pub(crate) const SAID_TINY: &str = "Tiny stitches one after another";
pub(crate) const SAID_JUMPS: &str = "Long jumps left uncut";
/// How the issues [`fix_for`] knows a fix for begin (the rest of each
/// message says how much, and where).
pub(crate) const SAID_TOO_SMALL: &str = "Too small to fill";
pub(crate) const SAID_SMALL_TYPE: &str = "Looks like small lettering";
pub(crate) const SAID_NARROW_FILL: &str = "Narrow for a fill";
pub(crate) const SAID_SATIN_LONG: &str = "Stitches too long: this satin";
pub(crate) const SAID_SATIN_THIN: &str = "Satin only";
pub(crate) const SAID_TOO_BIG: &str = "Design is";
pub(crate) const SAID_TURN_FITS: &str = "Turned a quarter turn, it fits.";
pub(crate) const SAID_OFF_CENTER: &str = "Outside the hoop's sewing field where it sits: moved to the center, it fits.";
pub(crate) const SAID_EDGE: &str = "Close to the hoop's edge";
pub(crate) const SAID_CORNER_OUT: &str = "Part of the design is outside the hoop's sewing field";
pub(crate) const SAID_GAP: &str = "Gap under";
pub(crate) const SAID_COVERED: &str = "Covered by objects on top";
pub(crate) const SAID_TURN_ROOM: &str = "turn it a quarter turn, which leaves that.";

/// What can be done about an issue with no judgement in it: what the
/// issue's own message says to do, the same every time. Fix Issues (and
/// the agents' `fix_issues`) makes these, and leaves the rest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Fix {
    /// Sew the object in this stitch type.
    Kind(Kind),
    /// Turn on a satin's automatic split.
    AutoSplit,
    /// The document's shortest stitch back up to the usual.
    MinStitch,
    /// Short stitches on a satin's tight curves, to spread needle holes.
    ShortStitches,
    /// Leave out what later objects cover (the document's setting).
    RemoveOverlaps,
    /// Cut the thread before the object rather than carry it there.
    TrimBefore,
    /// Put the design in the middle of the hoop.
    Center,
    /// Turn the whole design a quarter turn (and center it).
    Turn,
    /// A bigger hoop of the document's machine, one the design fits.
    BiggerHoop,
    /// A fill's holes too narrow to stay open, filled in: thread closes
    /// them up anyway (see `Document::fill_small_holes`).
    FillHoles,
    // The rest are choices: never made unasked ([`fixes_for`] offers them).
    /// The object made this much bigger, in percent of its size (130:
    /// 30% bigger), about its middle.
    Scale(u32),
    /// The object taken out of the design.
    Remove,
    /// A satin made this much wider, in hundredths of a millimetre: a
    /// line's width, or a shape's outline grown by half of it all round.
    Widen(u32),
    /// Short gaps sewn across, not cut (the document's Connect).
    Connect,
    /// The object's pieces of stitching too short to trim taken out of
    /// its stitches (which are then as edited by hand).
    RemovePieces,
    /// The whole design made smaller, to fit its hoop with room at the edge.
    ShrinkToFit,
}

/// Every fix `issue` can be given, the one that needs no judgement
/// ([`fix_for`], what Fix Issues makes) first when it has one: the choices
/// its row offers. `shapes` and `lim`: how much bigger an object too small
/// has to be made.
pub fn fixes_for(issue: &Issue, shapes: &[Shape], lim: &crate::limits::Limits) -> Vec<Fix> {
    let m = issue.message.as_str();
    let on_object = issue.shape.is_some();
    let mut out: Vec<Fix> = fix_for(issue).into_iter().collect();
    // How much bigger takes what was measured (the message's first number,
    // mm) to its limit, and a little over.
    let grow = |measured: Option<f64>| -> Option<Fix> {
        let limit = limit_for(issue).map(|f| (f.get)(lim))?;
        let was = measured.filter(|v| *v > 0.0)?;
        let pct = (limit / was * 103.0).ceil();
        (pct > 100.0 && pct <= 400.0).then_some(Fix::Scale((pct as u32).max(105)))
    };
    let said = || {
        m.split(|c: char| !(c.is_ascii_digit() || c == '.'))
            .find_map(|w| w.trim_matches('.').parse::<f64>().ok())
    };
    let more: Vec<Fix> = match () {
        _ if on_object && m.starts_with(SAID_TOO_SMALL) => {
            grow(said()).into_iter().chain([Fix::Remove]).collect()
        }
        _ if on_object && m.starts_with(SAID_SMALL_TYPE) => {
            // (Its height isn't in the message: its box's is.)
            let tall = issue.shape.and_then(|i| shapes.get(i)).map(|s| {
                let mut b = Bounds::empty();
                match &s.geometry {
                    Geometry::Fill { rings, .. } => rings.iter().flatten().for_each(|&p| b.add(p)),
                    Geometry::Stroke { lines, .. } => lines.iter().flat_map(|(l, _)| l).for_each(|&p| b.add(p)),
                }
                b.height() / 10.0
            });
            grow(tall).into_iter().collect()
        }
        _ if on_object && m.starts_with(SAID_NARROW_FILL) => grow(said()).into_iter().collect(),
        _ if on_object && m.starts_with(SAID_SATIN_THIN) => {
            // (Wider by what its mean width is short of the limit.)
            let short = said().map(|mean| lim.narrowest_satin * 1.03 - mean).filter(|d| *d > 0.0);
            short
                .map(|d| Fix::Widen(((d * 100.0).ceil() as u32).max(10)))
                .into_iter()
                .chain(grow(said()))
                .collect()
        }
        // (Its thin parts: how thin isn't said. A third of a millimetre
        // wider, and again if that isn't enough.)
        _ if on_object && m.contains("% of this satin is under") => vec![Fix::Widen(30), Fix::Scale(125)],
        _ if on_object && m.starts_with(SAID_SATIN_LONG) => vec![Fix::Kind(Kind::Fill)],
        _ if on_object && m.starts_with(SAID_COVERED) => vec![Fix::Remove],
        _ if on_object && m.contains(SAID_PIECES) => vec![Fix::RemovePieces, Fix::Connect],
        _ if m.contains(SAID_PIECES) => vec![Fix::Connect],
        _ if !on_object && m.starts_with(SAID_TOO_BIG) => vec![Fix::BiggerHoop, Fix::ShrinkToFit],
        _ if !on_object && m.starts_with(SAID_CORNER_OUT) => vec![Fix::BiggerHoop, Fix::ShrinkToFit],
        _ if !on_object && m.starts_with(SAID_EDGE) => vec![Fix::ShrinkToFit],
        _ => Vec::new(),
    };
    for f in more {
        if !out.contains(&f) {
            out.push(f);
        }
    }
    out
}

/// The fix for `issue`, if it has one that needs no judgement.
pub fn fix_for(issue: &Issue) -> Option<Fix> {
    let m = issue.message.as_str();
    let on_object = issue.shape.is_some();
    Some(match () {
        _ if on_object && m.starts_with(SAID_TOO_SMALL) => Fix::Kind(Kind::Run),
        _ if on_object && m.starts_with(SAID_SMALL_TYPE) => Fix::Kind(Kind::Satin),
        _ if on_object && m.starts_with(SAID_NARROW_FILL) => Fix::Kind(Kind::Satin),
        _ if on_object && m.starts_with(SAID_SATIN_LONG) => Fix::AutoSplit,
        _ if on_object && m.starts_with(SAID_SATIN_THIN) => Fix::Kind(Kind::Run),
        _ if m.starts_with(SAID_TINY) => Fix::MinStitch,
        _ if on_object && m.starts_with(SAID_HOLES) => Fix::ShortStitches,
        _ if m.starts_with(SAID_THICK) => Fix::RemoveOverlaps,
        _ if on_object && m.starts_with(SAID_JUMPS) => Fix::TrimBefore,
        _ if on_object && m.starts_with(SAID_GAP) => Fix::FillHoles,
        _ if !on_object && m == SAID_OFF_CENTER => Fix::Center,
        _ if !on_object && m.starts_with(SAID_TOO_BIG) && m.ends_with(SAID_TURN_FITS) => Fix::Turn,
        _ if !on_object && m.starts_with(SAID_TOO_BIG) => Fix::BiggerHoop,
        _ if !on_object && m.starts_with(SAID_CORNER_OUT) && m.ends_with(SAID_TURN_FITS) => Fix::Turn,
        _ if !on_object && m.starts_with(SAID_CORNER_OUT) => Fix::BiggerHoop,
        // (Close to the edge in a hoop it fits: turned if that leaves the
        // room; a bigger hoop is the person's to choose.)
        _ if !on_object && m.starts_with(SAID_EDGE) && m.ends_with(SAID_TURN_ROOM) => Fix::Turn,
        _ => return None,
    })
}
/// What says which issue `issue` is, to ignore it by (see
/// `Settings::ignored`): its object's element, and what it's about without
/// its numbers, so it stays ignored as the object changes size. Worded as
/// for one where it counts something, so it stays ignored as the count
/// goes from one to more.
pub fn issue_key(issue: &Issue, shapes: &[Shape]) -> String {
    let what = one_wording(numbers_hashed(&brief(&issue.message)));
    match issue.shape.and_then(|i| shapes.get(i)) {
        Some(s) => format!("{}{}:{what}", s.id, if s.outline { "~" } else { "" }),
        None => format!(":{what}"),
    }
}

/// A key as [`issue_key`] makes it now, from one saved by an older
/// version (worded as for more than one: "# stitches too short").
pub fn issue_key_now(key: &str) -> std::borrow::Cow<'_, str> {
    for (more, one) in wordings() {
        if let Some(head) = key.strip_suffix(more.as_str()).filter(|h| h.ends_with(':')) {
            return format!("{head}{one}").into();
        }
    }
    key.into()
}

/// `text` with each number in it as one `#`, and no stop at its end.
fn numbers_hashed(text: &str) -> String {
    let mut what = String::new();
    for c in text.chars() {
        if c.is_ascii_digit() || ((c == '.' || c == ',') && what.ends_with('#')) {
            if !what.ends_with('#') {
                what.push('#');
            }
        } else {
            what.push(c);
        }
    }
    what.trim_end_matches(['.', ',']).to_string()
}

/// Each sentence that counts something, briefly: as for more than one,
/// and as for one (see [`numbers_hashed`]).
fn wordings() -> &'static [(String, String)] {
    static WORDINGS: std::sync::OnceLock<Vec<(String, String)>> = std::sync::OnceLock::new();
    WORDINGS.get_or_init(|| {
        // (Each value as a number: brief, then hashed, as a message is.)
        let key = |template: &str| {
            let mut filled = String::new();
            let mut rest = template;
            while let Some(i) = rest.find('{') {
                filled.push_str(&rest[..i]);
                filled.push('2');
                rest = rest[i..].find('}').map_or("", |e| &rest[i + e + 1..]);
            }
            filled.push_str(rest);
            numbers_hashed(&brief(&filled))
        };
        crate::issue_text::ALL
            .iter()
            .filter_map(|s| Some((key(s.other?), key(s.one))))
            .filter(|(more, one)| more != one)
            .collect()
    })
}

fn one_wording(what: String) -> String {
    match wordings().iter().find(|(more, _)| *more == what) {
        Some((_, one)) => one.clone(),
        None => what,
    }
}

/// Whether `hole` (a ring inside another of its shape's) is too narrow to
/// stay open, `across` units: its box's narrower side.
fn narrow_hole(hole: &Polyline, across: f64) -> bool {
    let b = ring_bounds(std::slice::from_ref(hole));
    b.width().min(b.height()) < across
}

/// A fill's holes narrower than `across` units, as the "Gap under"
/// warning finds them: each ring inside another of its rings (a hole cut
/// in it, or a sliver where two of its outlines overlap) that's narrow.
pub fn narrow_holes(rings: &[Polyline], rule: crate::geom::FillRule, across: f64) -> Vec<Polyline> {
    satin::components(rings, rule)
        .into_iter()
        .flat_map(|c| c.into_iter().skip(1))
        .filter(|hole| narrow_hole(hole, across))
        .collect()
}

/// Where the issues are explained, one section each (see [`guide_for`]).
pub const GUIDE_URL: &str = "https://zigzag.diy/guides/issues/";

/// The section of the issues guide that explains `issue`: what it is, why
/// it matters and how to fix it. (Its id on the page: `docs` lists them.)
pub fn guide_for(issue: &Issue) -> Option<&'static str> {
    let m = issue.message.as_str();
    Some(match () {
        _ if m.contains(" too short: under ") => "too-short",
        _ if m.contains(" too long: over ") => "too-long",
        _ if m.contains(SAID_PIECES) => "hard-to-trim",
        _ if m.starts_with(SAID_TINY) => "tiny-stitches",
        _ if m.starts_with(SAID_HOLES) => "needle-holes",
        _ if m.starts_with(SAID_THICK) => "thread-piles-up",
        _ if m.starts_with(SAID_JUMPS) => "long-jumps",
        _ if m.starts_with("Thread shows on top") => "thread-shows",
        _ if m.starts_with("Drawn thread route shows") => "route-shows",
        _ if m.starts_with(SAID_TOO_BIG) => "too-big",
        _ if m.starts_with(SAID_CORNER_OUT) => "too-big",
        _ if m == SAID_OFF_CENTER => "off-center",
        _ if m.starts_with(SAID_EDGE) => "hoop-edge",
        _ if m.starts_with("Covered by objects on top") => "covered",
        _ if m.starts_with(SAID_TOO_SMALL) => "too-small",
        _ if m.starts_with(SAID_SMALL_TYPE) => "small-lettering",
        _ if m.starts_with(SAID_NARROW_FILL) => "narrow-fill",
        _ if m.starts_with(SAID_GAP) => "narrow-gap",
        _ if m.starts_with(SAID_ROWS) => "satin-rows",
        _ if m.starts_with("Long stitches split") => "satin-split",
        _ if m.starts_with(SAID_SATIN_LONG) => "satin-too-wide",
        _ if m.starts_with(SAID_SATIN_THIN) => "satin-too-thin",
        _ if m.contains("% of this satin is under") => "satin-thin-in-places",
        _ if m.starts_with(SAID_FILLED) => "sewn-as-fill",
        _ if m.starts_with("Couldn't work out") => "not-sewn",
        _ => return None,
    })
}

/// The address of the guide's section `id`.
pub fn guide_url(id: &str) -> String {
    format!("{GUIDE_URL}#{id}")
}

/// The same, on the site in the language `lang` (the app's code: `de`,
/// `pt_BR`, `zh_Hans`…); in English for one the site isn't in.
pub fn guide_url_in(id: &str, lang: &str) -> String {
    let site = match lang {
        "pt_BR" => "pt",
        "zh_Hans" => "zh",
        l if ["de", "fr", "es", "it", "nl", "pl", "tr", "ja", "ko", "vi", "hi", "bn"].contains(&l) => l,
        _ => return guide_url(id),
    };
    format!("https://zigzag.diy/{site}/guides/issues/#{id}")
}

/// Every section [`guide_for`] links to, for the page to have one each.
pub const GUIDE_SECTIONS: [&str; 24] = [
    "too-short", "too-long", "hard-to-trim", "tiny-stitches", "needle-holes", "thread-piles-up",
    "long-jumps", "thread-shows", "route-shows", "too-big", "off-center", "hoop-edge", "covered",
    "too-small", "small-lettering", "narrow-fill", "narrow-gap", "satin-rows", "satin-split",
    "satin-too-wide", "satin-too-thin", "satin-thin-in-places", "sewn-as-fill", "not-sewn",
];

/// The person's limit `issue` was found by (Settings › Checks), if it was
/// one of theirs: where to change where the line is drawn.
pub fn limit_for(issue: &Issue) -> Option<&'static crate::limits::Field> {
    let m = issue.message.as_str();
    let on_object = issue.shape.is_some();
    let key = match () {
        _ if m.starts_with(SAID_SATIN_THIN) || m.contains("% of this satin is under") => "narrowest_satin",
        _ if m.starts_with(SAID_SATIN_LONG) => "widest_satin",
        _ if on_object && m.starts_with(SAID_TOO_SMALL) => "smallest_fill",
        _ if m.starts_with(SAID_NARROW_FILL) => "narrowest_fill",
        _ if m.starts_with(SAID_SMALL_TYPE) => "smallest_letters",
        _ if m.starts_with(SAID_GAP) => "narrowest_gap",
        _ if !on_object && m.starts_with(SAID_EDGE) => "hoop_room",
        _ if m.starts_with(SAID_JUMPS) => "longest_jump",
        _ if m.contains(SAID_PIECES) => "shortest_piece",
        _ if m.starts_with(SAID_THICK) => "thickest_thread",
        _ => return None,
    };
    crate::limits::Limits::fields().find(|f| f.key == key)
}

/// What the planner's note says first of a satin's part that couldn't be
/// a column and is filled instead: the object is set to one stitch type
/// and sewn in another, so it's a warning, and the studio says it beside
/// the stitch types.
pub const SAID_FILLED: &str = "Sewn as a fill, not satin";
/// And how the note begins on a satin stroke too wide for one stitch
/// across it, sewn in rows of shorter ones that turn with it.
pub const SAID_ROWS: &str = "Sewn in rows that turn with it";
/// The authored directions were skipped and regular satin planning took over.
pub const SAID_SATIN_GUIDES: &str = "Some satin guides aren't used";

/// `message` in the language the window's in, to show a person (see
/// [`issue_text`](crate::issue_text)). Issues themselves, and what agents
/// are told of them, stay in English.
pub fn display_message(message: &str) -> std::borrow::Cow<'_, str> {
    crate::issue_text::shown(message)
}

/// What a check's message is about, in a few words, where there isn't
/// room for all of it. Each message says that first, then, after a colon,
/// a semicolon or a full stop, the rest; and what's in brackets is detail.
/// (Of a translated one as well: Japanese, Chinese and Korean, Hindi and
/// Bengali have their own marks, some with no space after.)
pub fn brief(message: &str) -> String {
    let mut out = String::new();
    let mut deep = 0usize;
    let mut chars = message.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '(' | '（' => deep += 1,
            ')' | '）' => deep = deep.saturating_sub(1),
            _ if deep > 0 => {}
            '：' | '；' | '。' | '।' => break,
            // (Not a decimal point.)
            ':' | ';' | '.' if chars.peek().is_none_or(|n| n.is_whitespace()) => break,
            // (One space, where brackets were.)
            ' ' if out.ends_with(' ') => {}
            _ => out.push(c),
        }
    }
    let said = out.trim_end();
    if said.is_empty() { message.to_string() } else { said.to_string() }
}

/// Travel that lies over finished stitching in plain sight: found by
/// [`exposed_travel`].
#[derive(Clone, Debug, PartialEq)]
pub struct Exposed {
    /// The input shape the travel is for.
    pub shape: usize,
    /// Which of the planner's ways it took.
    pub how: crate::design::TravelHow,
    /// How much of the travel shows, mm.
    pub mm: f64,
    /// How many stitches already sewn it crosses.
    pub rows: usize,
    /// Where (the middle of its first stretch that shows), units.
    pub at: P,
    /// The stretches of it that show, units: what to light up on the
    /// canvas.
    pub shown: Vec<(P, P)>,
}

/// Travel that crosses this many stitches already sewn, in plain sight,
/// is said in the checks: a couple of millimetres across a fill's rows.
pub const EXPOSED_ROWS: usize = 8;

/// Inside a fill that fades, travel in plain sight is said once this
/// much of it shows, mm: less is a hop among the fill's own open rows,
/// over what's under them (see [`check`]).
const FADE_SHOWS_MM: f64 = 5.0;

/// Stitches a travel path crosses closer together than this (units: a
/// satin's stitches at 0.4 mm, over and back, are this far apart along
/// it) count by the distance they take up, not one each.
const ROW_WORTH: f64 = 2.0;

/// How many rows' worth of stitches a path crosses, from how far along it
/// each crossing is. Rows as far apart as rows are sewn count one each.
/// Stitches crowded together (round the inside of a bend, or fanned into
/// a corner) are no more for travel to show across than the same
/// distance of plain rows: a run of crossings counts no more than fit,
/// [`ROW_WORTH`] apart, between its first and its last, and one over (a
/// zigzag crossed near its edge, where the stitch over and the stitch
/// back all but meet, is two threads at each place).
pub fn rows_worth(mut at: Vec<f64>) -> usize {
    at.sort_by(f64::total_cmp);
    let mut worth = 0.0;
    let mut i = 0;
    while i < at.len() {
        let mut j = i;
        while j + 1 < at.len() && at[j + 1] - at[j] <= 3.0 * ROW_WORTH {
            j += 1;
        }
        let count = (j - i + 1) as f64;
        worth += count.min(2.0 + (at[j] - at[i]) / ROW_WORTH);
        i = j + 1;
    }
    (worth + 0.5).floor() as usize
}

/// A stitch sewn across an earlier one at more than 60° (the sine of
/// that) lies over it there, and hides it: a fill's top rows over its
/// underlay. (Not rows side by side, which run the same way.)
const BURIES: f64 = 0.87;

/// The sine of the angle between two directions.
fn cross_sin(u: P, v: P) -> f64 {
    let (lu, lv) = (u.len(), v.len());
    if lu < 1e-9 || lv < 1e-9 {
        return 0.0;
    }
    ((u.x * v.y - u.y * v.x) / (lu * lv)).abs()
}

/// Every stitch of a design as the straight lines it lies along (a fill's
/// rows, a satin's stitches), with where each is in the sewing order and
/// its thread, indexed in a grid for asking what lies near a point.
struct Seg {
    a: P,
    b: P,
    first: usize,
    last: usize,
    color: [u8; 3],
}

struct StitchIndex {
    segs: Vec<Seg>,
    bases: Vec<Vec<usize>>,
    origin: P,
    cell: f64,
    gw: usize,
    gh: usize,
    grid: Vec<Vec<usize>>,
    overflow: Vec<usize>,
}
impl StitchIndex {
    fn near(q: P, s: &Seg) -> bool {
        Self::within(q, s, COVER)
    }

    /// Whether stitch `s` passes within `r` units of `q`.
    fn within(q: P, s: &Seg, r: f64) -> bool {
        let ab = s.b - s.a;
        let len2 = ab.x * ab.x + ab.y * ab.y;
        let t = if len2 > 0.0 {
            (((q.x - s.a.x) * ab.x + (q.y - s.a.y) * ab.y) / len2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let delta = s.a.lerp(s.b, t) - q;
        delta.x.abs() <= r && delta.y.abs() <= r && delta.len() <= r
    }

    fn visit_near(&self, q: P, mut f: impl FnMut(&Seg) -> bool) -> bool {
        if self.gw > 0 && self.gh > 0 {
            let qx = ((q.x - self.origin.x) / self.cell).floor() as i64;
            let qy = ((q.y - self.origin.y) / self.cell).floor() as i64;
            let y0 = (qy - 1).max(0);
            let y1 = (qy + 1).min(self.gh as i64 - 1);
            let x0 = (qx - 1).max(0);
            let x1 = (qx + 1).min(self.gw as i64 - 1);
            if y0 <= y1 && x0 <= x1 {
                for cy in y0..=y1 {
                    let row = cy as usize * self.gw;
                    for cx in x0..=x1 {
                        for &si in &self.grid[row + cx as usize] {
                            if f(&self.segs[si]) {
                                return true;
                            }
                        }
                    }
                }
            }
        }
        for &si in &self.overflow {
            if f(&self.segs[si]) {
                return true;
            }
        }
        false
    }

    fn near_any(&self, q: P, mut pred: impl FnMut(&Seg) -> bool) -> bool {
        self.visit_near(q, |s| pred(s) && Self::near(q, s))
    }

    fn near_two(&self, q: P, mut pred: impl FnMut(&Seg) -> bool) -> bool {
        let mut first_match: Option<usize> = None;
        if self.gw > 0 && self.gh > 0 {
            let qx = ((q.x - self.origin.x) / self.cell).floor() as i64;
            let qy = ((q.y - self.origin.y) / self.cell).floor() as i64;
            let y0 = (qy - 1).max(0);
            let y1 = (qy + 1).min(self.gh as i64 - 1);
            let x0 = (qx - 1).max(0);
            let x1 = (qx + 1).min(self.gw as i64 - 1);
            if y0 <= y1 && x0 <= x1 {
                for cy in y0..=y1 {
                    let row = cy as usize * self.gw;
                    for cx in x0..=x1 {
                        for &si in &self.grid[row + cx as usize] {
                            if first_match == Some(si) {
                                continue;
                            }
                            let s = &self.segs[si];
                            if pred(s) && Self::near(q, s) {
                                if first_match.is_some() {
                                    return true;
                                }
                                first_match = Some(si);
                            }
                        }
                    }
                }
            }
        }
        for &si in &self.overflow {
            if first_match == Some(si) {
                continue;
            }
            let s = &self.segs[si];
            if pred(s) && Self::near(q, s) {
                if first_match.is_some() {
                    return true;
                }
                first_match = Some(si);
            }
        }
        false
    }
}

impl StitchIndex {
    fn of(design: &Design) -> Option<StitchIndex> {
        // Every stitch as the straight lines it lies along (a fill's rows, a
        // satin's stitches), with where each is in the sewing order.
        let mut segs: Vec<Seg> = Vec::new();
        let mut bases: Vec<Vec<usize>> = Vec::new();
        let mut base = 0;
        for block in &design.blocks {
            let mut of_block = Vec::new();
            for run in &block.runs {
                of_block.push(base);
                let pts = &run.pts;
                let mut i = 0;
                while i + 1 < pts.len() {
                    let d = pts[i + 1] - pts[i];
                    let mut j = i + 1;
                    while j + 1 < pts.len() {
                        let e = pts[j + 1] - pts[j];
                        let (cross, dot) = (d.x * e.y - d.y * e.x, d.x * e.x + d.y * e.y);
                        if dot > 0.0 && cross.abs() <= 1e-6 * dot {
                            j += 1;
                        } else {
                            break;
                        }
                    }
                    segs.push(Seg {
                        a: pts[i],
                        b: pts[j],
                        first: base + i,
                        last: base + j,
                        color: block.color,
                    });
                    i = j;
                }
                base += pts.len();
            }
            bases.push(of_block);
        }
        if segs.is_empty() {
            return None;
        }
        // Index `segs` in a 2D uniform spatial grid (with cell >= COVER and a safe
        // cell cap) so `by` queries and 3x3 `near` checks stay local.
        let mut seg_bounds = Bounds::empty();
        for s in &segs {
            seg_bounds.add(s.a);
            seg_bounds.add(s.b);
        }
        const MAX_GRID_CELLS: usize = 262_144;
        const MAX_SEG_CELLS: usize = 64;
        let bw = (seg_bounds.max.x - seg_bounds.min.x).max(1.0);
        let bh = (seg_bounds.max.y - seg_bounds.min.y).max(1.0);
        let grid_ok = seg_bounds.min.x.is_finite()
            && seg_bounds.min.y.is_finite()
            && seg_bounds.max.x.is_finite()
            && seg_bounds.max.y.is_finite();
        let (origin, cell, gw, gh) = if grid_ok {
            let cell = COVER
                .max(10.0)
                .max((bw * bh / MAX_GRID_CELLS as f64).sqrt())
                .max(bw / 4096.0)
                .max(bh / 4096.0);
            let gw = ((seg_bounds.max.x - seg_bounds.min.x) / cell).floor() as usize + 1;
            let gh = ((seg_bounds.max.y - seg_bounds.min.y) / cell).floor() as usize + 1;
            if gw.checked_mul(gh).is_some_and(|n| n <= MAX_GRID_CELLS * 2) {
                (seg_bounds.min, cell, gw, gh)
            } else {
                (seg_bounds.min, COVER.max(10.0), 0, 0)
            }
        } else {
            (P::default(), COVER.max(10.0), 0, 0)
        };
        let mut grid: Vec<Vec<usize>> = vec![Vec::new(); gw * gh];
        let mut overflow: Vec<usize> = Vec::new();
        if gw > 0 && gh > 0 {
            for (si, s) in segs.iter().enumerate() {
                let x0 = (((s.a.x.min(s.b.x) - origin.x) / cell).floor() as i64)
                    .clamp(0, gw as i64 - 1) as usize;
                let x1 = (((s.a.x.max(s.b.x) - origin.x) / cell).floor() as i64)
                    .clamp(0, gw as i64 - 1) as usize;
                let y0 = (((s.a.y.min(s.b.y) - origin.y) / cell).floor() as i64)
                    .clamp(0, gh as i64 - 1) as usize;
                let y1 = (((s.a.y.max(s.b.y) - origin.y) / cell).floor() as i64)
                    .clamp(0, gh as i64 - 1) as usize;
                if (x1 - x0 + 1).saturating_mul(y1 - y0 + 1) > MAX_SEG_CELLS {
                    overflow.push(si);
                } else {
                    for cy in y0..=y1 {
                        let row = cy * gw;
                        for cx in x0..=x1 {
                            grid[row + cx].push(si);
                        }
                    }
                }
            }
        } else {
            overflow.extend(0..segs.len());
        }
        Some(StitchIndex {
            segs,
            bases,
            origin,
            cell,
            gw,
            gh,
            grid,
            overflow,
        })
    }
}

/// Travel that crosses stitches no oftener than this (units between
/// crossings) is running along them, not across.
const ALONG: f64 = 7.0;

/// How near (units) a later stitch must pass for it to cover a point of
/// travel: thread is about 0.4 mm wide, and a fill's rows or a satin's
/// stitches are no further apart than that.
const COVER: f64 = 3.0;

/// The design's travel (stitches that only take the thread from one piece
/// of stitching to the next) that crosses stitches sewn before it and
/// isn't covered by stitches sewn after: running stitch lying on top of
/// finished work. Travel under what's sewn later, or along the line of a
/// row still to come, doesn't count; nor does a short hop.
///
/// Worked out from the stitches themselves, whatever the planner meant:
/// the check on its travel rules.
pub fn exposed_travel(design: &Design) -> Vec<Exposed> {
    exposed_travel_with(design, &OnceCell::new())
}

/// [`exposed_travel`], with the design's stitch index made once for all
/// that ask for it in one check.
fn exposed_travel_with(design: &Design, index: &OnceCell<Option<StitchIndex>>) -> Vec<Exposed> {
    // (Travel sewn across what its thread blends into, by the document's
    // leave, was chosen for not showing, as the colors go; and travel
    // drawn by hand is the person's own way for it. Neither is looked at:
    // a design with no other travel has nothing to find, and needn't have
    // its every stitch gathered to find it.)
    let judged = |t: &crate::design::Travel| {
        !matches!(
            t.how,
            crate::design::TravelHow::Blend | crate::design::TravelHow::Routed
        )
    };
    if !design.travels.iter().any(judged) {
        return Vec::new();
    }
    let Some(seg_grid) = index.get_or_init(|| StitchIndex::of(design)) else {
        return Vec::new();
    };
    let (segs, bases) = (&seg_grid.segs, &seg_grid.bases);
    let side = |a: P, b: P, c: P| (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
    // (How far along a to b it's crossed, if it is.)
    let crosses = |a: P, b: P, s: &Seg| {
        let (sa, sb) = (side(s.a, s.b, a), side(s.a, s.b, b));
        (side(a, b, s.a) * side(a, b, s.b) < 0.0 && sa * sb < 0.0)
            .then(|| a.dist(b) * sa / (sa - sb))
    };
    let mut stamp: Vec<u32> = vec![0; segs.len()];
    let mut epoch: u32 = 0;
    let mut by: Vec<usize> = Vec::new();
    let mut out = Vec::new();
    for t in design.travels.iter().filter(|t| judged(t)) {
        let Some(pts) = design
            .blocks
            .get(t.block)
            .and_then(|b| b.runs.get(t.run))
            .map(|r| &r.pts)
        else {
            continue;
        };
        let Some(&base) = bases.get(t.block).and_then(|b| b.get(t.run)) else {
            continue;
        };
        if pts.is_empty() {
            continue;
        }
        let (from, to) = (t.from.min(pts.len() - 1), t.to.min(pts.len() - 1));
        if to <= from {
            continue;
        }
        let way = &pts[from..=to];
        let mut b = Bounds::empty();
        way.iter().for_each(|&q| b.add(q));
        let (lo, hi) = (b.min - P::new(COVER, COVER), b.max + P::new(COVER, COVER));
        epoch = epoch.wrapping_add(1);
        if epoch == 0 {
            stamp.fill(0);
            epoch = 1;
        }
        by.clear();
        let mut add_if_in = |si: usize| {
            if stamp[si] == epoch {
                return;
            }
            stamp[si] = epoch;
            let s = &segs[si];
            if s.a.x.max(s.b.x) >= lo.x
                && s.a.x.min(s.b.x) <= hi.x
                && s.a.y.max(s.b.y) >= lo.y
                && s.a.y.min(s.b.y) <= hi.y
            {
                by.push(si);
            }
        };
        if seg_grid.gw > 0 && seg_grid.gh > 0 {
            let x0 = ((lo.x - seg_grid.origin.x) / seg_grid.cell).floor() as i64;
            let x1 = ((hi.x - seg_grid.origin.x) / seg_grid.cell).floor() as i64;
            let y0 = ((lo.y - seg_grid.origin.y) / seg_grid.cell).floor() as i64;
            let y1 = ((hi.y - seg_grid.origin.y) / seg_grid.cell).floor() as i64;
            let cy0 = y0.max(0);
            let cy1 = y1.min(seg_grid.gh as i64 - 1);
            let cx0 = x0.max(0);
            let cx1 = x1.min(seg_grid.gw as i64 - 1);
            if cy0 <= cy1 && cx0 <= cx1 {
                for cy in cy0..=cy1 {
                    let row = cy as usize * seg_grid.gw;
                    for cx in cx0..=cx1 {
                        for &si in &seg_grid.grid[row + cx as usize] {
                            add_if_in(si);
                        }
                    }
                }
            }
        }
        for &si in &seg_grid.overflow {
            add_if_in(si);
        }
        // Preserve exact segment order for bit-identical `bare` summation.
        by.sort_unstable();
        let (g0, g1) = (base + from, base + to);
        // Where the way from a to b crosses stitch `s`, if it shows there:
        // `s` was sewn before it, and no layer of stitching sewn since
        // (two stitches or more) lies across `s` at that place. (A fill's
        // underlay under its top rows, a satin's under its stitches, is
        // hidden: the travel lies on what's over it, and is counted
        // crossing that. One stitch across it, a jump, hides nothing.)
        let seen = |a: P, b: P, s: &Seg| -> Option<f64> {
            if s.last > g0 {
                return None;
            }
            let d = crosses(a, b, s)?;
            let q = a + (b - a).norm() * d;
            let along = (s.b - s.a).norm();
            let buried = seg_grid.near_two(q, |t| {
                t.first >= s.last && t.last <= g0 && cross_sin(along, t.b - t.a) > BURIES
            });
            (!buried).then_some(d)
        };
        let (mut mm, mut rows, mut at) = (0.0, 0, None);
        let mut shown = Vec::new();
        for w in way.windows(2) {
            let (wx0, wx1) = (w[0].x.min(w[1].x), w[0].x.max(w[1].x));
            let (wy0, wy1) = (w[0].y.min(w[1].y), w[0].y.max(w[1].y));
            let crossed: Vec<f64> = by
                .iter()
                .filter_map(|&si| {
                    let s = &segs[si];
                    if s.a.x.max(s.b.x) < wx0
                        || s.a.x.min(s.b.x) > wx1
                        || s.a.y.max(s.b.y) < wy0
                        || s.a.y.min(s.b.y) > wy1
                    {
                        return None;
                    }
                    seen(w[0], w[1], s)
                })
                .collect();
            let over = rows_worth(crossed.clone());
            // (Travel along the rows, or nearly, crosses one now and
            // then and lies among them like another row: it's across
            // them, a row or more every 0.7 mm, that it shows.)
            if (over as f64) < w[0].dist(w[1]) / ALONG {
                continue;
            }
            // (Along its length, not at its ends: those are on the edge
            // of what was sewn last and what's sewn next.)
            let covered = (1..=3).all(|k| {
                let q = w[0].lerp(w[1], k as f64 / 4.0);
                seg_grid.near_any(q, |s| s.first >= g1)
            });
            // Or it lies along a row already sewn, like another stitch
            // of it: what it crosses there is underneath that row.
            let along = !covered && {
                let d = w[1] - w[0];
                let len = w[0].dist(w[1]);
                (1..=3).all(|k| {
                    let q = w[0].lerp(w[1], k as f64 / 4.0);
                    seg_grid.near_any(q, |s| {
                        let e = s.b - s.a;
                        s.last <= g0 && (d.x * e.y - d.y * e.x).abs() <= 0.26 * len * s.a.dist(s.b)
                    })
                })
            };
            if !covered && !along {
                // What it crosses where nothing sewn later lies over it:
                // a long stitch that starts across finished stitching and
                // goes on under the column sewn next shows for its first
                // part alone.
                let (len, dir) = (w[0].dist(w[1]), (w[1] - w[0]).norm());
                let bare: Vec<f64> = crossed
                    .iter()
                    .copied()
                    .filter(|&d| {
                        let q = w[0] + dir * d;
                        !seg_grid.near_any(q, |s| s.first >= g1)
                    })
                    .collect();
                if bare.is_empty() {
                    continue;
                }
                mm += len / 10.0 * bare.len() as f64 / crossed.len() as f64;
                let middle = bare.iter().sum::<f64>() / bare.len() as f64;
                at.get_or_insert(w[0] + dir * middle);
                rows += rows_worth(bare);
                shown.push((w[0], w[1]));
            }
        }
        if let Some(at) = at {
            out.push(Exposed {
                shape: t.shape,
                how: t.how,
                mm,
                rows,
                at,
                shown,
            });
        }
    }
    out
}

/// How much of a stretch of travel shows, and why: what [`travel_seen`]
/// finds for each stretch of a design's travel.
#[derive(Clone, Debug, PartialEq)]
pub struct TravelSeen {
    /// The input shape the travel is for.
    pub shape: usize,
    /// Which of the planner's ways it took.
    pub how: crate::design::TravelHow,
    /// Its whole length, mm.
    pub mm: f64,
    /// How much of it lies under stitches sewn after it, mm: out of sight.
    pub hidden_mm: f64,
    /// How much lies on bare cloth, mm.
    pub cloth_mm: f64,
    /// How much lies on top of stitches sewn before it, mm: running along
    /// them (`along_mm`, within 15° of the stitch it lies on) or across.
    pub across_mm: f64,
    pub along_mm: f64,
    /// What shows: each millimetre that isn't hidden, counted by how much
    /// the thread stands out against what it lies on ([`crate::design::contrast`]:
    /// 0 for a thread on its own color, 1 for another color altogether).
    pub seen_mm: f64,
    /// The travel in short pieces (from, to, how much each shows, 0 to 1;
    /// a negative number for a piece that's hidden), for drawing it.
    pub pieces: Vec<(P, P, f64)>,
}

/// Travel that shows at least this much ([`TravelSeen::seen_mm`]) is a
/// line on the work: about a millimetre of thread in plain sight.
pub const TRAVEL_SEEN_MM: f64 = 1.0;

/// A way drawn by hand is said to show when this much of it (mm) does: a
/// millimetre and a bit was judged not to be seen by eye (2026-12-05), and
/// a note for it would only be a nuisance.
pub const ROUTE_SHOWS_MM: f64 = 2.0;

/// The length of the pieces travel is judged in, units.
const SEEN_PIECE: f64 = 5.0;

/// How much each stretch of the design's travel shows, from its stitches
/// as sewn: covered by any stitch sewn after it (within a thread's width,
/// as [`exposed_travel`] has it), or else lying on the last stitch sewn
/// before it there, or on the cloth, and showing by how much its thread
/// stands out against that. All travel is judged, whichever way the
/// planner took it (Blend's and the person's own ways too).
pub fn travel_seen(design: &Design, cloth: [u8; 3]) -> Vec<TravelSeen> {
    travel_seen_of(design, cloth, |_| true, &OnceCell::new())
}

/// [`travel_seen`] of the ways drawn by hand alone (see
/// [`crate::design::Design::routes`]): nothing to measure, and no stitches
/// looked at, in a design without one.
pub fn route_seen(design: &Design, cloth: [u8; 3]) -> Vec<TravelSeen> {
    if design.routes.is_empty() {
        return Vec::new();
    }
    route_seen_with(design, cloth, &OnceCell::new())
}

fn route_seen_with(design: &Design, cloth: [u8; 3], index: &OnceCell<Option<StitchIndex>>) -> Vec<TravelSeen> {
    travel_seen_of(design, cloth, |t| t.how == crate::design::TravelHow::Routed, index)
}

fn travel_seen_of(
    design: &Design,
    cloth: [u8; 3],
    keep: impl Fn(&crate::design::Travel) -> bool,
    index: &OnceCell<Option<StitchIndex>>,
) -> Vec<TravelSeen> {
    if !design.travels.iter().any(&keep) {
        return Vec::new();
    }
    let Some(idx) = index.get_or_init(|| StitchIndex::of(design)) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for t in design.travels.iter().filter(|t| keep(t)) {
        let Some(block) = design.blocks.get(t.block) else {
            continue;
        };
        let Some(pts) = block.runs.get(t.run).map(|r| &r.pts) else {
            continue;
        };
        let Some(&base) = idx.bases.get(t.block).and_then(|b| b.get(t.run)) else {
            continue;
        };
        if pts.is_empty() {
            continue;
        }
        let (from, to) = (t.from.min(pts.len() - 1), t.to.min(pts.len() - 1));
        if to <= from {
            continue;
        }
        // (Its own stitches are the points from..=to: what was sewn before
        // ends at g0, what's sewn after begins at g1.)
        let (g0, g1) = (base + from, base + to);
        let mut seen = TravelSeen {
            shape: t.shape,
            how: t.how,
            mm: 0.0,
            hidden_mm: 0.0,
            cloth_mm: 0.0,
            across_mm: 0.0,
            along_mm: 0.0,
            seen_mm: 0.0,
            pieces: Vec::new(),
        };
        for w in pts[from..=to].windows(2) {
            let len = w[0].dist(w[1]);
            if len < 1e-9 {
                continue;
            }
            let dir = (w[1] - w[0]).norm();
            let n = (len / SEEN_PIECE).ceil().max(1.0) as usize;
            let piece = len / n as f64;
            for k in 0..n {
                let a = w[0].lerp(w[1], k as f64 / n as f64);
                let b = w[0].lerp(w[1], (k + 1) as f64 / n as f64);
                let q = a.lerp(b, 0.5);
                let mm = piece / 10.0;
                seen.mm += mm;
                // (Under a thread sewn after it: one passing within half
                // a thread's width. A fill's rows 0.45 mm apart cover all
                // of it; an open fill's a millimetre apart, half.)
                if idx.visit_near(q, |s| s.first >= g1 && StitchIndex::within(q, s, BURIED)) {
                    seen.hidden_mm += mm;
                    seen.pieces.push((a, b, -1.0));
                    continue;
                }
                // The stitch it lies on: the last sewn before it there.
                // (Its order, which way it runs, its thread.)
                let mut top: Option<(usize, P, [u8; 3])> = None;
                idx.visit_near(q, |s| {
                    // (The test comes before the distance's: ask both.)
                    if s.last <= g0
                        && top.is_none_or(|t| s.first > t.0)
                        && StitchIndex::near(q, s)
                    {
                        top = Some((s.first, s.b - s.a, s.color));
                    }
                    false
                });
                let shows = match top {
                    Some((_, along, color)) => {
                        if cross_sin(dir, along) <= ALONG_SIN {
                            seen.along_mm += mm;
                        } else {
                            seen.across_mm += mm;
                        }
                        crate::design::contrast(block.color, color)
                    }
                    None => {
                        seen.cloth_mm += mm;
                        crate::design::contrast(block.color, cloth)
                    }
                };
                seen.seen_mm += mm * shows;
                seen.pieces.push((a, b, shows));
            }
        }
        out.push(seen);
    }
    out
}

/// How near (units) a stitch sewn later must pass over a point of travel
/// to hide it: half a thread's width.
const BURIED: f64 = 2.5;

/// Travel within 15° (the sine of that) of the stitch it lies on runs
/// along it.
const ALONG_SIN: f64 = 0.26;

/// A piece of thread between two cuts with fewer stitches than this, or
/// shorter than the limit's shortest piece, is one a trimmer can miss.
const SHORT_PIECE_STITCHES: usize = 4;
/// This many needle points within [`HOLE_SPOT`] units of each other (a
/// square that size) cut the cloth rather than sew it.
const HOLES: usize = 8;
const HOLE_SPOT: f64 = 2.0;
/// This many stitches in a row that average under [`TINY`] units move so
/// little thread that it frays at the needle and breaks. (The stretch
/// that broke a customer's thread on a Brother Skitch, time after time,
/// averaged 0.27 mm; the short stitches every plan has, at the ends of a
/// fill's rows and in a narrow satin's tip, average 0.35 mm and more, and
/// one short stitch among long ones is nothing.)
const TINY_STITCHES: usize = 10;
const TINY: f64 = 3.0;
/// More thread than this over a square millimetre (mm of it) is piling
/// up: about four layers of satin. (One layer at 0.4 mm is 5 mm of
/// thread a square millimetre; a fill at 0.25 mm, 4. A border over a
/// patch over a ground, each with its underlay, is about 16, and sews.)
const DENSE: f64 = 20.0;
// (What Issues says piles up is the person's limit, `Limits::thickest_thread`,
// 20 as usual; the Density Map's colors stay at these.)
/// Each position represents a quarter-mm square of cloth. Measurements
/// integrate thread over a full square mm centered at that position.
const DENSE_CELL: f64 = 2.5;
const SIDE: usize = 4;
const WINDOW: f64 = DENSE_CELL * SIDE as f64;
/// Positions in a spot (a square millimetre of them) worth telling a person
/// about where it's only just over the limit. One [`WELL_OVER`] it, times
/// the limit, is told of however small it is: thread piled on a millimetre
/// of cloth is over the limit at few positions besides its middle.
const LEAST_SPOT: usize = SIDE * SIDE;
const WELL_OVER: f64 = 1.25;
/// Thread over a square millimetre (mm of it) that is thick, though it
/// still sews: about three layers, as where a border, a patch and a ground
/// overlap. View › Density Map shows it yellow, and what's over
/// [`PILED`] red.
pub const THICK: f64 = 12.0;
/// Thread over a square millimetre (mm of it) that piles up: Issues says
/// so (the same as [`DENSE`]).
pub const PILED: f64 = DENSE;

/// (A stitch point: its block, run and place in the run.)
type Point = (usize, usize, usize);

// Large or disjoint designs use small independent rasters. Each tile owns
// its output cells and has three extra input rows and columns at the top
// and left, so the filter sees the same samples at every tile boundary.
const TILE_W: usize = 64;
const TILE_H: usize = 4;
const EDGE: usize = SIDE - 1;
const STRIDE: usize = TILE_W + EDGE;
type DensityTile = Box<[f32; STRIDE * (TILE_H + EDGE)]>;

/// Overlapping square-mm measurements. Store a 0.25 mm raster and
/// integrate it with two four-tap passes, independent of stitch count.
/// Only replay stitches for attribution when a window exceeds the limit.
pub struct ThreadDensity {
    origin: P,
    cols: usize,
    mm: Vec<f32>,
    sparse: std::collections::HashMap<(i64, i64), usize>,
    tiles: Vec<((i64, i64), DensityTile)>,
    // Cache the four neighbors touched by the last few samples. Most
    // consecutive thread samples hit the same tile or straddle one seam.
    recent: [usize; 4],
    peak: Option<(P, f64)>,
}

impl ThreadDensity {
    fn for_plan(design: &Design, bounds: Bounds) -> Self {
        let grid = Self::new_grid(bounds);
        if grid.cols > 0 || bounds.is_empty() {
            return grid;
        }
        // A lone needle point across a jump carries no thread. Exclude
        // these before falling back to a sparse raster for a huge design.
        let mut sewn = Bounds::empty();
        for r in design.blocks.iter().flat_map(|b| &b.runs) {
            if r.pts.len() > 1 {
                for &p in &r.pts {
                    sewn.add(p);
                }
            }
        }
        Self::new_grid(sewn)
    }

    fn new_grid(b: Bounds) -> Self {
        let cols = (b.width() / DENSE_CELL).ceil() as usize;
        let rows = (b.height() / DENSE_CELL).ceil() as usize;
        // Allow windows to extend beyond the first and last sample. A
        // distant stray stitch mustn't allocate a grid the size of its box.
        let cols = cols.saturating_add(SIDE);
        let rows = rows.saturating_add(SIDE);
        // A contiguous grid is cheaper than tiles on large sewing fields.
        // Keep a smaller bound on 32-bit targets, including the web editor.
        let max_bytes = if usize::BITS == 32 { 16 << 20 } else { 32 << 20 };
        let len = cols
            .checked_mul(rows)
            .filter(|&n| n <= max_bytes / size_of::<f32>() && !b.is_empty())
            .unwrap_or(0);
        Self {
            origin: if b.is_empty() { P::default() } else { b.min },
            cols: if len == 0 { 0 } else { cols },
            mm: vec![0.; len],
            sparse: Default::default(),
            tiles: Vec::new(),
            recent: [usize::MAX; 4],
            peak: None,
        }
    }

    fn sample(origin: P, a: P, b: P, d: f64, mut deposit: impl FnMut(i64, i64, f32)) {
        if d <= 0. || !d.is_finite() {
            return;
        }
        let count = ((d / DENSE_CELL).ceil() as usize).clamp(1, 4096);
        let length = (d / count as f64) as f32;
        for j in 0..count {
            let p = a.lerp(b, (j as f64 + 0.5) / count as f64) - origin;
            let bin = |u: f64| ((u / DENSE_CELL).floor() as i64).clamp(0, i64::MAX - 4);
            deposit(bin(p.x), bin(p.y), length);
        }
    }

    fn add(&mut self, a: P, b: P, d: f64) {
        let w = self.cols;
        if w != 0 {
            Self::sample(self.origin, a, b, d, |x, y, length| {
                self.mm[y as usize * w + x as usize] += length;
            });
        } else {
            Self::sample(self.origin, a, b, d, |x, y, length| {
                let (w, h) = (TILE_W as i64, TILE_H as i64);
                for ty in y / h..=(y + EDGE as i64) / h {
                    let row = (y + EDGE as i64 - ty * h) as usize;
                    for tx in x / w..=(x + EDGE as i64) / w {
                        let col = (x + EDGE as i64 - tx * w) as usize;
                        let slot = (tx as usize & 1) + 2 * (ty as usize & 1);
                        let key = (tx, ty);
                        let index = &mut self.recent[slot];
                        if self.tiles.get(*index).is_none_or(|t| t.0 != key) {
                            *index = *self.sparse.entry(key).or_insert_with(|| {
                                self.tiles.push((key, Box::new([0.; STRIDE * (TILE_H + EDGE)])));
                                self.tiles.len() - 1
                            });
                        }
                        self.tiles[*index].1[row * STRIDE + col] += length;
                    }
                }
            });
        }
    }

    // Use independent contiguous slices for the four inputs. This lets the
    // compiler vectorize both passes and keeps the original sum order.
    fn integrate(mm: &mut [f32], w: usize, row: &mut [f32]) {
        for dst in mm.chunks_exact_mut(w) {
            row[EDGE..].copy_from_slice(dst);
            for i in 0..w {
                dst[i] = row[i + 3] + (row[i + 2] + row[i + 1] + row[i]);
            }
        }
        for y in (1..mm.len() / w).rev() {
            let (above, rest) = mm.split_at_mut(y * w);
            let dst = &mut rest[..w];
            if y >= EDGE {
                let (a, bc) = above[(y - EDGE) * w..].split_at(w);
                let (b, c) = bc.split_at(w);
                for i in 0..w {
                    dst[i] += c[i] + b[i] + a[i];
                }
            } else {
                for (i, v) in dst.iter_mut().enumerate() {
                    *v += above[(y - 1) * w + i] + if y == 2 { above[i] } else { 0. };
                }
            }
        }
    }

    fn finish(&mut self) {
        let key = if self.cols != 0 {
            let w = self.cols;
            Self::integrate(&mut self.mm, w, &mut vec![0.; w + EDGE]);
            // Thread lengths are nonnegative. Reducing their bit patterns
            // avoids coordinate division and tie breaking on every pixel.
            let max = self.mm.iter().map(|v| v.to_bits()).max().unwrap_or(0);
            if max == 0 {
                return;
            }
            let index = self.mm.chunks_exact(w).enumerate().skip(EDGE).step_by(SIDE)
                .find_map(|(y, row)| row.iter().skip(EDGE).step_by(SIDE)
                    .position(|v| v.to_bits() == max).map(|x| y * w + x * SIDE + EDGE))
                .or_else(|| self.mm.iter().position(|v| v.to_bits() == max));
            index.map(|i| ((i % w) as i64, (i / w) as i64, f32::from_bits(max)))
        } else {
            let mut row = [0.; STRIDE + EDGE];
            // Process tiles in insertion order while each one is hot.
            // Ignore the input halo when locating the peak.
            let mut best = None;
            let mut max = 0;
            for ((tx, ty), tile) in &mut self.tiles {
                Self::integrate(&mut **tile, STRIDE, &mut row);
                let current = tile.chunks_exact(STRIDE).skip(EDGE)
                    .flat_map(|row| &row[EDGE..]).map(|v| v.to_bits()).max().unwrap_or(0);
                if current < max || current == 0 { continue; }
                for (y, values) in tile.chunks_exact(STRIDE).skip(EDGE).enumerate() {
                    for (x, &value) in values[EDGE..].iter().enumerate() {
                        if value.to_bits() != current { continue; }
                        let (x, y) = (*tx * TILE_W as i64 + x as i64, *ty * TILE_H as i64 + y as i64);
                        if current > max
                            || best.is_none_or(|(i, j, _)| Self::prefer(x, y) > Self::prefer(i, j))
                        {
                            max = current;
                            best = Some((x, y, value));
                        }
                    }
                }
            }
            best
        };
        self.peak = key.map(|(x, y, v)| (self.center(x, y), v as f64 / 10.));
    }

    fn tile_cells(&self) -> impl Iterator<Item = (i64, i64, f32)> + '_ {
        self.tiles.iter().flat_map(|((tx, ty), tile)| {
            tile.chunks_exact(STRIDE).skip(EDGE).enumerate().flat_map(move |(y, row)| {
                row[EDGE..].iter().enumerate().filter_map(move |(x, &v)| {
                    (v > 0.).then_some((tx * TILE_W as i64 + x as i64, ty * TILE_H as i64 + y as i64, v))
                })
            })
        })
    }

    // For a plateau, keep the aligned square where possible. Deterministic
    // in both the sparse and rectangular layouts.
    fn prefer(x: i64, y: i64) -> (bool, i64, i64) {
        (x % 4 == 3 && y % 4 == 3, -y, -x)
    }

    fn center(&self, x: i64, y: i64) -> P {
        let offset = DENSE_CELL - WINDOW / 2.;
        self.origin
            + P::new(
                x as f64 * DENSE_CELL + offset,
                y as f64 * DENSE_CELL + offset,
            )
    }

    fn cells(&self) -> impl Iterator<Item = (i64, i64, f32)> + '_ {
        self.mm
            .iter()
            .enumerate()
            .filter(|(_, v)| **v > 0.)
            .map(|(i, &v)| ((i % self.cols) as i64, (i / self.cols) as i64, v))
            .chain(self.tile_cells())
    }

    /// For each excessive window, find the stitch that pushed it over the
    /// limit, in sewing order. No per-pixel owner allocation on normal work.
    fn excessive(&self, design: &Design, limit: f64) -> Vec<(P, f64, Point)> {
        if self.peak() <= limit {
            return Vec::new();
        }
        // What each excessive window can still take before it's over; the
        // others never run out. (A hair under its own total, which was
        // summed at another precision, so every one of them does.)
        let room = |v: f32| (limit * 10.).min(v as f64 * 0.999) as f32;
        let mut over: Vec<((i64, i64), Point)> = Vec::new();
        if self.cols != 0 {
            let w = self.cols;
            let mut left = vec![f32::INFINITY; self.mm.len()];
            // Where a sample counts toward an excessive window.
            let mut active = vec![false; self.mm.len()];
            for (i, &v) in self.mm.iter().enumerate() {
                if v as f64 / 10. > limit {
                    left[i] = room(v);
                    let (x, y) = (i % w, i / w);
                    for j in y.saturating_sub(3)..=y {
                        active[j * w + x.saturating_sub(3)..=j * w + x].fill(true);
                    }
                }
            }
            Self::replay(design, self.origin, |x, y, add, at| {
                let i = y as usize * w + x as usize;
                if !active[i] {
                    return;
                }
                for row in (i..).step_by(w).take(SIDE) {
                    for (k, left) in left[row..row + SIDE].iter_mut().enumerate() {
                        if *left >= 0. {
                            *left -= add;
                            if *left < 0. {
                                over.push(((x + k as i64, (row / w) as i64), at));
                            }
                        }
                    }
                }
            });
        } else {
            let mut left: std::collections::HashMap<_, _> = self
                .tile_cells()
                .filter(|&(_, _, v)| v as f64 / 10. > limit)
                .map(|(x, y, v)| ((x, y), room(v)))
                .collect();
            Self::replay(design, self.origin, |x, y, add, at| {
                for j in y..=y + 3 {
                    for i in x..=x + 3 {
                        if let Some(left) = left.get_mut(&(i, j))
                            && *left >= 0.
                        {
                            *left -= add;
                            if *left < 0. {
                                over.push(((i, j), at));
                            }
                        }
                    }
                }
            });
        }
        let value = |(x, y): (i64, i64)| {
            let v = match self.cols {
                0 => {
                    let (w, h) = (TILE_W as i64, TILE_H as i64);
                    let tile = &self.tiles[self.sparse[&(x / w, y / h)]].1;
                    tile[((y % h) as usize + EDGE) * STRIDE + (x % w) as usize + EDGE]
                }
                w => self.mm[y as usize * w + x as usize],
            };
            v as f64 / 10.
        };
        let mut over = Self::spots(over, |cell| value(cell) >= limit * WELL_OVER);
        // Most preferred first: `Reverse(prefer)`, as one ascending key.
        Self::sort_cells(&mut over, true);
        over.into_iter()
            .map(|((x, y), at)| (self.center(x, y), value((x, y)), at))
            .collect()
    }

    /// Rows top to bottom, each left to right; `aligned_first` puts
    /// [`Self::prefer`]'s aligned squares ahead of the rest. One sort, so the
    /// web build carries one copy of the sorting code (each distinct key
    /// is its own ~4.6 KB copy).
    #[cfg_attr(target_arch = "wasm32", inline(never))]
    fn sort_cells(cells: &mut [((i64, i64), Point)], aligned_first: bool) {
        // Native builds can afford a separate key for the frequent row
        // sort, keeping the alignment check out of its comparisons.
        #[cfg(not(target_arch = "wasm32"))]
        if !aligned_first {
            cells.sort_unstable_by_key(|&((x, y), _)| (y, x));
            return;
        }
        cells.sort_unstable_by_key(move |&((x, y), _)| {
            (!(aligned_first && x % 4 == 3 && y % 4 == 3), y, x)
        });
    }

    /// `cells` without those in spots smaller than [`LEAST_SPOT`], unless
    /// `well_over` is so of one of a spot's. A spot is cells that touch,
    /// whichever objects' thread they're put down to.
    fn spots(
        mut cells: Vec<((i64, i64), Point)>,
        well_over: impl Fn((i64, i64)) -> bool,
    ) -> Vec<((i64, i64), Point)> {
        fn root(of: &mut [usize], mut i: usize) -> usize {
            while of[i] != i {
                of[i] = of[of[i]];
                i = of[i];
            }
            i
        }
        Self::sort_cells(&mut cells, false);
        let mut of: Vec<usize> = (0..cells.len()).collect();
        // (The row above is passed through once, in step with this one.)
        let mut above = 0;
        for i in 0..cells.len() {
            let (x, y) = cells[i].0;
            while (cells[above].0.1, cells[above].0.0) < (y - 1, x - 1) {
                above += 1;
            }
            let beside = (i > 0 && cells[i - 1].0 == (x - 1, y)).then(|| i - 1);
            let over = (above..i).take_while(|&k| cells[k].0.1 == y - 1 && cells[k].0.0 <= x + 1);
            for k in beside.into_iter().chain(over) {
                let (a, b) = (root(&mut of, i), root(&mut of, k));
                of[a.max(b)] = a.min(b);
            }
        }
        let mut size = vec![0; cells.len()];
        for i in 0..cells.len() {
            let r = root(&mut of, i);
            of[i] = r;
            size[r] += if well_over(cells[i].0) { LEAST_SPOT } else { 1 };
        }
        let mut i = 0;
        cells.retain(|_| {
            i += 1;
            size[of[i - 1]] >= LEAST_SPOT
        });
        cells
    }

    /// Every sample of `design`'s thread again, with the stitch it's of.
    fn replay(design: &Design, origin: P, mut each: impl FnMut(i64, i64, f32, Point)) {
        for (bi, block) in design.blocks.iter().enumerate() {
            if design.sewn_apart(bi) {
                continue;
            }
            for (ri, run) in block.runs.iter().enumerate() {
                for (k, s) in run.pts.windows(2).enumerate() {
                    Self::sample(origin, s[0], s[1], s[0].dist(s[1]), |x, y, add| {
                        each(x, y, add, (bi, ri, k + 1));
                    });
                }
            }
        }
    }

    pub fn of(design: &Design) -> Self {
        let mut grid = Self::for_plan(design, design.bounds());
        for (bi, block) in design.blocks.iter().enumerate() {
            if design.sewn_apart(bi) {
                continue;
            }
            for run in &block.runs {
                for s in run.pts.windows(2) {
                    grid.add(s[0], s[1], s[0].dist(s[1]));
                }
            }
        }
        grid.finish();
        grid
    }

    /// Side of the display pixel in design units.
    pub fn square(&self) -> f64 {
        DENSE_CELL
    }

    /// Visible pixels, by top left corner and mm of thread per mm².
    pub fn within(&self, lo: P, hi: P) -> impl Iterator<Item = (P, f64)> + '_ {
        let first = self.center(0, 0) - P::new(DENSE_CELL / 2., DENSE_CELL / 2.);
        let span = |a: f64, b: f64, o: f64, n: usize| {
            (((a.min(b) - o) / DENSE_CELL).floor() as usize).min(n)
                ..(((a.max(b) - o) / DENSE_CELL).ceil() as usize).min(n)
        };
        let xs = span(lo.x, hi.x, first.x, self.cols);
        let ys = span(lo.y, hi.y, first.y, self.mm.len() / self.cols.max(1));
        let point = move |x: f64, y: f64| first + P::new(x * DENSE_CELL, y * DENSE_CELL);
        let grid = ys
            .flat_map(move |y| xs.clone().map(move |x| (x, y)))
            .filter_map(move |(x, y)| {
                let v = self.mm[y * self.cols + x];
                (v > 0.).then(|| (point(x as f64, y as f64), v as f64 / 10.))
            });
        grid.chain(self.tile_cells().filter_map(move |(x, y, v)| {
            let p = point(x as f64, y as f64);
            (p.x + DENSE_CELL >= lo.x.min(hi.x)
                && p.x <= lo.x.max(hi.x)
                && p.y + DENSE_CELL >= lo.y.min(hi.y)
                && p.y <= lo.y.max(hi.y))
            .then_some((p, v as f64 / 10.))
        }))
    }

    /// Center and value of the most heavily stitched square millimetre.
    pub fn peak_at(&self) -> Option<(P, f64)> {
        self.peak
    }
    pub fn peak(&self) -> f64 {
        self.peak.map_or(0., |(_, v)| v)
    }
    pub fn over(&self, mm: f64) -> (usize, usize) {
        self.cells().fold((0, 0), |(a, n), (_, _, v)| {
            (a + 1, n + usize::from(v as f64 / 10. > mm))
        })
    }
}

/// What a machine would make of the stitches themselves, whatever they're
/// for: the faults a shop's pre-flight check looks for before a file goes
/// on the machine. Stitches shorter than the document's shortest (a
/// machine drops them), stitches too long to sew, pieces between cuts too
/// short to trim reliably, tiny stitches one after another, needle points
/// piled in one spot, and thread piled too thick. Each is said once for each object it's found in
/// (`None`: a design that doesn't say whose its stitches are). The first
/// three are what a machine does; the last two are a judgement of how
/// much is too much, and are notes.
pub fn machine_issues(design: &Design, opt: &PlanOptions) -> Vec<Issue> {
    machine_scan(design, opt, None).0
}

/// One place an issue is found, to show on the canvas: the stitches it's
/// about, their needle points, the squares it covers (units), and what's
/// wrong there in a few words. Found again when it's asked for
/// ([`places`]): nothing of it is kept with a plan.
#[derive(Clone, Debug, Default)]
pub struct Place {
    /// Stitches to light up, each a line of needle points.
    pub lines: Vec<Vec<P>>,
    /// Needle points to mark.
    pub points: Vec<P>,
    /// First needle of a continuous piece or individual stitch in the
    /// plan. Coordinates alone cannot distinguish overlapping passes.
    first: Option<Point>,
    /// Squares to mark (thread piled thick, holes bunched).
    pub squares: Vec<Bounds>,
    /// What's wrong here: "0.5 mm between cuts".
    pub label: String,
    /// How bad (the worst first).
    how: f64,
}

impl Place {
    /// The design's one-based stitch numbers for a short, contiguous
    /// place. Never guess at a range across objects, travel or missing points.
    pub fn stitch_range(&self, design: &Design, shape: usize, edited: bool) -> Option<std::ops::RangeInclusive<usize>> {
        const MAX_POINTS: usize = 5;
        let first = self.first?;
        if !(2..=MAX_POINTS).contains(&self.points.len()) {
            return None;
        }
        let mut sewn = design.numbered_stitches(shape, edited);
        let start = sewn.find(|stitch| stitch.at == first)?;
        if start.p != self.points[0] {
            return None;
        }
        for (k, &p) in self.points.iter().enumerate().skip(1) {
            let stitch = sewn.next()?;
            if stitch.at != (first.0, first.1, first.2 + k) || p != stitch.p {
                return None;
            }
        }
        Some(start.number..=start.number + self.points.len() - 1)
    }

    /// The box round everything it marks (units).
    pub fn bounds(&self) -> Bounds {
        let mut b = Bounds::empty();
        self.lines.iter().flatten().chain(&self.points).for_each(|&p| b.add(p));
        for q in &self.squares {
            b.add(q.min);
            b.add(q.max);
        }
        b
    }
}

/// Each place `issue` is found in `design`, the worst first: the stitches
/// too short, the piece between cuts, the needle points piled up, the
/// thread on top. Empty for an issue that's about a whole object (too
/// narrow, too small) or one this doesn't know.
pub fn places(shapes: &[Shape], design: &Design, opt: &PlanOptions, cloth: [u8; 3], issue: &Issue) -> Vec<Place> {
    let m = issue.message.as_str();
    if m.starts_with(SAID_SATIN_GUIDES)
        && m.contains("rows cross a gap")
        && let Some(g) = issue.shape.and_then(|i| shapes.get(i)).and_then(|s| s.guides())
        && let Some(p) = g.checked_rails().err().and_then(|error| error.gap)
    {
        return vec![Place {
            points: vec![p],
            label: say!(AT_GAP),
            ..Default::default()
        }];
    }
    // A satin too thin: where it is, the stitches across its column that
    // are under the limit (a crescent's tips, a letter's hairlines).
    if m.starts_with(SAID_SATIN_THIN) || m.contains("% of this satin is under") {
        let Some(s) = issue.shape.and_then(|i| shapes.get(i)) else {
            return Vec::new();
        };
        let limit = opt.limits.narrowest_satin * 10.0;
        let lines: Vec<Vec<P>> = satin_rails(s)
            .iter()
            .filter_map(|r| r.as_ref().ok())
            .flat_map(|r| satin::pairs(r, 5.0))
            .filter(|(a, b)| a.dist(*b) < limit)
            .map(|(a, b)| vec![a, b])
            .collect();
        if lines.is_empty() {
            return Vec::new();
        }
        return vec![Place {
            lines,
            label: say!(AT_THIN, limit = dp(opt.limits.narrowest_satin, 1)),
            ..Default::default()
        }];
    }
    let machine = [SHORT, LONG, SAID_PIECES, SAID_TINY, SAID_HOLES, SAID_THICK, SAID_JUMPS];
    if let Some(&what) = machine.iter().find(|w| m.contains(**w)) {
        return machine_scan(design, opt, Some((what, issue.shape))).1;
    }
    let mut out: Vec<Place> = if m.starts_with(SAID_SHOWS) {
        exposed_travel(design)
            .into_iter()
            .filter(|e| Some(e.shape) == issue.shape && e.rows >= EXPOSED_ROWS)
            .map(|e| Place {
                lines: e.shown.iter().map(|&(a, b)| vec![a, b]).collect(),
                label: say!(AT_SHOWS, n = e.rows),
                how: e.rows as f64,
                ..Default::default()
            })
            .collect()
    } else if m.starts_with(SAID_ROUTE) {
        route_seen(design, cloth)
            .into_iter()
            .filter(|t| Some(t.shape) == issue.shape && t.seen_mm >= ROUTE_SHOWS_MM)
            .map(|t| Place {
                lines: t.pieces.iter().filter(|p| p.2 > 0.0).map(|&(a, b, _)| vec![a, b]).collect(),
                label: say!(AT_ROUTE, seen = dp(t.seen_mm, 0)),
                how: t.seen_mm,
                ..Default::default()
            })
            .collect()
    } else {
        Vec::new()
    };
    out.retain(|p| !p.bounds().is_empty());
    out.sort_by(|a, b| b.how.total_cmp(&a.how));
    out
}

/// Whether `issue` is about needle points of one object that can be put
/// right by hand, in its stitches ([`places`] finds them).
pub fn by_hand(issue: &Issue) -> bool {
    let m = issue.message.as_str();
    issue.shape.is_some() && [SHORT, LONG, SAID_PIECES, SAID_TINY, SAID_HOLES].iter().any(|w| m.contains(w))
}

/// How [`machine_issues`] says of stitches too short or too long, and of
/// travel and routes that show (for [`places`] to know them by).
const SHORT: &str = "too short: under";
const LONG: &str = "too long: over";
const SAID_SHOWS: &str = "Thread shows on top";
const SAID_ROUTE: &str = "Drawn thread route shows";

/// [`machine_issues`], and with `keep` (what's said, and whose), each
/// place that is found.
fn machine_scan(design: &Design, opt: &PlanOptions, keep: Option<(&str, Option<usize>)>) -> (Vec<Issue>, Vec<Place>) {
    let mut out = Vec::new();
    let b = design.bounds();
    if b.is_empty() {
        return (out, Vec::new());
    }
    // Whose stitch point `k` of run `ri` of block `bi` is.
    let owner = |bi: usize, ri: usize, k: usize| -> Option<usize> {
        let spans = design.stitch_shapes.get(bi)?.get(ri)?;
        let i = spans.partition_point(|s| s.0 <= k);
        i.checked_sub(1).map(|j| spans[j].1)
    };
    // Counted per object, with where the first (or worst) one is; and,
    // for the object kept, each place.
    #[derive(Default)]
    struct Tally {
        by: Vec<(Option<usize>, usize, P, f64)>,
        keep: Option<Option<usize>>,
        places: Vec<Place>,
    }
    impl Tally {
        fn new(said: &str, keep: Option<(&str, Option<usize>)>) -> Tally {
            Tally {
                keep: keep.filter(|k| k.0 == said).map(|k| k.1),
                ..Default::default()
            }
        }
        /// One more for `shape`, at `p`, this bad (the worst is kept),
        /// and the place it is, when it's being kept.
        fn add(&mut self, shape: Option<usize>, p: P, how: f64, place: impl FnOnce() -> Place) {
            if self.keep == Some(shape) {
                self.places.push(Place { how, ..place() });
            }
            match self.by.iter_mut().find(|t| t.0 == shape) {
                Some(t) => {
                    t.1 += 1;
                    if how > t.3 {
                        (t.2, t.3) = (p, how);
                    }
                }
                None => self.by.push((shape, 1, p, how)),
            }
        }
    }
    let (mut short, mut long, mut pieces) =
        (Tally::new(SHORT, keep), Tally::new(LONG, keep), Tally::new(SAID_PIECES, keep));
    let mut tiny = Tally::new(SAID_TINY, keep);
    // (A hair under the shortest: one that's exactly it is fine.)
    let shortest = opt.min_stitch - 1e-3;
    let lim = &opt.limits;
    let (long_stitch, short_piece, long_jump) =
        (lim.longest_stitch * 10.0, lim.shortest_piece * 10.0, lim.longest_jump * 10.0);
    // Needle points counted by the spot they're in: a grid of spots over
    // the design (a map of them for one too big for that, a stray stitch
    // far off; a map for every design took many times as long on a big
    // one). `piled`: the spots that fill, as they do, with the point that
    // filled each.
    let spot_of = |q: P| {
        (
            (q.x / HOLE_SPOT).floor() as i64,
            (q.y / HOLE_SPOT).floor() as i64,
        )
    };
    let (first, last) = (spot_of(b.min), spot_of(b.max));
    let (gw, gh) = (
        last.0.saturating_sub(first.0).saturating_add(1).max(1) as usize,
        last.1.saturating_sub(first.1).saturating_add(1).max(1) as usize,
    );
    let dense = gw.checked_mul(gh).is_some_and(|n| n <= 16_000_000);
    let mut grid = vec![0u16; if dense { gw * gh } else { 0 }];
    let mut sparse: std::collections::HashMap<(i64, i64), u16> = std::collections::HashMap::new();
    let in_grid = |cell: (i64, i64)| -> Option<usize> {
        let (x, y) = (cell.0 - first.0, cell.1 - first.1);
        (x >= 0 && y >= 0 && (x as usize) < gw && (y as usize) < gh)
            .then(|| y as usize * gw + x as usize)
    };
    let mut piled: Vec<((i64, i64), Point)> = Vec::new();
    let mut thread = ThreadDensity::for_plan(design, b);
    let mut upto = Vec::new();
    for (bi, block) in design.blocks.iter().enumerate() {
        // (Thread and holes in other fabric, which don't add up with these.)
        let apart = design.sewn_apart(bi);
        // A piece: the runs from one cut to the next.
        let mut piece: Option<(usize, f64, (usize, usize))> = None;
        let close = |piece: &mut Option<(usize, f64, (usize, usize))>, pieces: &mut Tally| {
            if let Some((stitches, len, (ri, k))) = piece.take()
                && (stitches < SHORT_PIECE_STITCHES || len < short_piece)
            {
                pieces.add(owner(bi, ri, k), block.runs[ri].pts[k], -len, || {
                    // (The piece: its runs up to the next cut.)
                    let mut lines = Vec::new();
                    for (j, r) in block.runs.iter().enumerate().skip(ri) {
                        if j > ri && r.trim_before {
                            break;
                        }
                        if !r.pts.is_empty() {
                            lines.push(r.pts.clone());
                        }
                    }
                    Place {
                        first: Some((bi, ri, k)),
                        points: lines.iter().flatten().copied().collect(),
                        lines,
                        label: say!(AT_PIECE, n = stitches, length = dp(len / 10.0, 1)),
                        ..Default::default()
                    }
                });
            }
        };
        for (ri, run) in block.runs.iter().enumerate() {
            if run.pts.is_empty() {
                continue;
            }
            if run.trim_before || ri == 0 {
                close(&mut piece, &mut pieces);
            }
            let p = piece.get_or_insert((0, 0.0, (ri, 0)));
            p.0 += run.pts.len().saturating_sub(1);
            for (k, &q) in run.pts.iter().enumerate().filter(|_| !apart) {
                let cell = spot_of(q);
                let count = match if dense { in_grid(cell) } else { None } {
                    Some(c) => &mut grid[c],
                    None => sparse.entry(cell).or_insert(0),
                };
                *count = count.saturating_add(1);
                if *count as usize == HOLES {
                    piled.push((cell, (bi, ri, k)));
                }
            }
            // Measure each stitch once for length, density, and the
            // prefix sums used to locate stretches of tiny stitches.
            upto.clear();
            upto.reserve(run.pts.len());
            upto.push(0.0);
            for (k, s) in run.pts.windows(2).enumerate() {
                let d = s[0].dist(s[1]);
                upto.push(upto[k] + d);
                if d < shortest {
                    short.add(owner(bi, ri, k + 1), s[1], -d, || Place {
                        lines: vec![s.to_vec()],
                        first: Some((bi, ri, k)),
                        points: s.to_vec(),
                        label: say!(AT_STITCH, length = dp(d / 10.0, 2)),
                        ..Default::default()
                    });
                }
                if d > long_stitch {
                    long.add(owner(bi, ri, k + 1), s[1], d, || Place {
                        lines: vec![s.to_vec()],
                        first: Some((bi, ri, k)),
                        points: s.to_vec(),
                        label: say!(AT_STITCH, length = dp(d / 10.0, 1)),
                        ..Default::default()
                    });
                }
                // The thread of this stitch, shared among the squares it
                // lies over.
                if !apart {
                    thread.add(s[0], s[1], d);
                }
            }
            let stitches = upto.len() - 1;
            p.1 += upto[stitches];
            let tiny_from = |k: usize| {
                k + TINY_STITCHES <= stitches
                    && upto[k + TINY_STITCHES] - upto[k] < TINY * TINY_STITCHES as f64
            };
            let mut k = 0;
            while k + TINY_STITCHES <= stitches {
                if !tiny_from(k) {
                    k += 1;
                    continue;
                }
                // (How short: the ten of it that are shortest.)
                let ten = |k: usize| upto[k + TINY_STITCHES] - upto[k];
                let (mut last, mut least) = (k, ten(k));
                while tiny_from(last + 1) {
                    last += 1;
                    least = least.min(ten(last));
                }
                let end = last + TINY_STITCHES;
                let mid = (k + end) / 2;
                tiny.add(owner(bi, ri, mid), run.pts[mid], -least / TINY_STITCHES as f64, || Place {
                    lines: vec![run.pts[k..=end].to_vec()],
                    points: run.pts[k..=end].to_vec(),
                    label: say!(AT_TINY, n = end - k, limit = dp(TINY / 10.0, 1)),
                    ..Default::default()
                });
                k = end;
            }
        }
        close(&mut piece, &mut pieces);
    }
    let mut kept: Vec<Place> = Vec::new();
    let mut say = |tally: Tally, level: Level, text: &dyn Fn(usize, P, f64) -> String| {
        kept.extend(tally.places);
        for (shape, count, p, how) in tally.by {
            out.push(Issue {
                shape,
                level,
                message: text(count, p, how),
                at: Some(p),
            });
        }
    };
    // (Where a message says one is, mm.)
    let (x, y) = (|p: P| dp(p.x / 10.0, 1), |p: P| dp(p.y / 10.0, 1));
    say(short, Level::Error, &|n, p, how| {
        say!(TOO_SHORT, n = n, limit = dp(opt.min_stitch / 10.0, 1), worst = dp(-how / 10.0, 2), x = x(p), y = y(p))
    });
    say(long, Level::Warning, &|n, p, how| {
        say!(TOO_LONG, n = n, limit = dp(long_stitch / 10.0, 1), worst = dp(how / 10.0, 1), x = x(p), y = y(p))
    });
    say(pieces, Level::Warning, &|n, p, how| {
        say!(
            HARD_TO_TRIM,
            n = n,
            few = SHORT_PIECE_STITCHES,
            limit = dp(short_piece / 10.0, 0),
            worst = dp(-how / 10.0, 1),
            x = x(p),
            y = y(p)
        )
    });
    say(tiny, Level::Warning, &|n, p, how| {
        say!(TINY, n = n, many = TINY_STITCHES, limit = dp(TINY / 10.0, 1), worst = dp(-how / 10.0, 2), x = x(p), y = y(p))
    });
    // Needle points piled in one spot, each spot once.
    let mut spots = Tally::new(SAID_HOLES, keep);
    // (In the order they filled: the same spots said the same way each
    // time. Whose a spot is: the point's that filled it.)
    for (cell, (bi, ri, k)) in piled {
        let count = match if dense { in_grid(cell) } else { None } {
            Some(c) => grid[c],
            None => sparse.get(&cell).copied().unwrap_or(0),
        };
        let p = P::new(
            (cell.0 as f64 + 0.5) * HOLE_SPOT,
            (cell.1 as f64 + 0.5) * HOLE_SPOT,
        );
        let half = P::new(HOLE_SPOT / 2.0, HOLE_SPOT / 2.0);
        spots.add(owner(bi, ri, k), p, count as f64, || Place {
            squares: vec![Bounds { min: p - half, max: p + half }],
            label: say!(AT_HOLES, n = count, limit = dp(HOLE_SPOT / 10.0, 1)),
            ..Default::default()
        });
    }
    // (A spot kept: the needle points in it, and the stitches to and from
    // them, found in one more pass.)
    if !spots.places.is_empty() {
        let cells: std::collections::HashMap<(i64, i64), usize> = spots
            .places
            .iter()
            .enumerate()
            .map(|(n, pl)| (spot_of(pl.squares[0].center()), n))
            .collect();
        for (_, block) in design.blocks.iter().enumerate().filter(|b| !design.sewn_apart(b.0)) {
            for run in &block.runs {
                for (k, &q) in run.pts.iter().enumerate() {
                    if let Some(&n) = cells.get(&spot_of(q)) {
                        let pl = &mut spots.places[n];
                        pl.points.push(q);
                        let (a, z) = (k.saturating_sub(1), (k + 1).min(run.pts.len() - 1));
                        pl.lines.push(run.pts[a..=z].to_vec());
                    }
                }
            }
        }
    }
    say(spots, Level::Info, &|n, p, how| {
        say!(HOLES, n = n, many = HOLES, limit = dp(HOLE_SPOT / 10.0, 1), worst = dp(how, 0), x = x(p), y = y(p))
    });
    // Each window contributes one display pixel to the affected area.
    thread.finish();
    let mut thick = Tally::new(SAID_THICK, keep);
    for (center, per, (bi, ri, k)) in thread.excessive(design, lim.thickest_thread) {
        let radius = P::new(DENSE_CELL / 2., DENSE_CELL / 2.);
        thick.add(owner(bi, ri, k), center, per, || Place {
            squares: vec![Bounds {
                min: center - radius,
                max: center + radius,
            }],
            ..Default::default()
        });
    }
    // (Squares kept: those that touch are one place, said by its worst.)
    if !thick.places.is_empty() {
        thick.places = join_squares(std::mem::take(&mut thick.places));
    }
    say(thick, Level::Info, &|n, p, how| {
        say!(
            THICK,
            area = dp(n as f64 / (SIDE * SIDE) as f64, 2),
            worst = dp(how, 0),
            x = x(p),
            y = y(p)
        )
    });
    // Moves from one run to the next with no cut, further than a stitch
    // can be: left as a loose thread across the design. (ZigZag's own plan
    // cuts anything over a millimetre; this is a file brought in, or one
    // whose cuts were taken out.)
    let mut jumps = Tally::new(SAID_JUMPS, keep);
    for (bi, block) in design.blocks.iter().enumerate() {
        let mut prev: Option<P> = None;
        for (ri, run) in block.runs.iter().enumerate() {
            let (Some(&first), Some(&last)) = (run.pts.first(), run.pts.last()) else {
                continue;
            };
            if let Some(q) = prev
                && !run.trim_before
            {
                let d = q.dist(first);
                if d > long_jump {
                    jumps.add(owner(bi, ri, 0), first, d, || Place {
                        lines: vec![vec![q, first]],
                        points: vec![q, first],
                        label: say!(AT_JUMP, length = dp(d / 10.0, 1)),
                        ..Default::default()
                    });
                }
            }
            prev = Some(last);
        }
    }
    say(jumps, Level::Warning, &|n, p, how| {
        say!(JUMPS, n = n, limit = dp(long_jump / 10.0, 1), worst = dp(how / 10.0, 1), x = x(p), y = y(p))
    });
    kept.sort_by(|a, b| b.how.total_cmp(&a.how));
    (out, kept)
}

/// Squares of thread piled thick (each a place of one square) joined
/// into places of the squares that touch, each said by its worst.
fn join_squares(squares: Vec<Place>) -> Vec<Place> {
    if squares.is_empty() {
        return Vec::new();
    }
    // Anchor grid indices to the minimum square corner so cells aligned to an
    // arbitrary design origin (e.g. -5.0 and +5.0 on odd-mm centered designs)
    // map to consecutive integers without skipping 0 across the axes.
    let origin = squares.iter().fold(
        P::new(f64::INFINITY, f64::INFINITY),
        |a, pl| P::new(a.x.min(pl.squares[0].min.x), a.y.min(pl.squares[0].min.y)),
    );
    let cell = |pl: &Place| {
        let c = pl.squares[0].min;
        (
            ((c.x - origin.x) / DENSE_CELL).round() as i64,
            ((c.y - origin.y) / DENSE_CELL).round() as i64,
        )
    };
    let at: std::collections::HashMap<(i64, i64), usize> =
        squares.iter().enumerate().map(|(n, pl)| (cell(pl), n)).collect();
    let mut group = vec![usize::MAX; squares.len()];
    let mut out: Vec<Place> = Vec::new();
    for start in 0..squares.len() {
        if group[start] != usize::MAX {
            continue;
        }
        let g = out.len();
        let mut place = Place::default();
        let mut todo = vec![start];
        group[start] = g;
        while let Some(n) = todo.pop() {
            place.squares.extend(squares[n].squares.iter().copied());
            place.how = place.how.max(squares[n].how);
            let (x, y) = cell(&squares[n]);
            for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1), (-1, -1), (1, 1), (-1, 1), (1, -1)] {
                if let Some(&m) = at.get(&(x + dx, y + dy))
                    && group[m] == usize::MAX
                {
                    group[m] = g;
                    todo.push(m);
                }
            }
        }
        place.label = format!("Up to {:.0} mm of thread per mm²", place.how);
        out.push(place);
    }
    out
}

/// A piece of a fill smaller than this across, units, is a speck: no
/// stitch is as short (0.3 mm), so it's never a letter or a dot of one.
const SPECK: f64 = 3.0;

fn ring_bounds(rings: &[Polyline]) -> Bounds {
    let mut b = Bounds::empty();
    rings.iter().flatten().for_each(|&p| b.add(p));
    b
}

/// What the checks measure of one shape, kept between runs: checking runs
/// after every replan, and these walk every point of the shape.
#[derive(Clone, Copy)]
enum Facts {
    Fill {
        parts: usize,
        small_parts: usize,
        /// Parts over [`PICTURE_PART`] smallest letters both ways.
        big_parts: usize,
        /// The most parts side by side in a row, as letters are (see
        /// [`most_in_a_row`]).
        in_a_row: usize,
        /// Center of the first hole narrower than the configured limit.
        narrow_gap: Option<P>,
    },
    /// Widest and mean width, mm (the mean by length: a stem counts for
    /// more than a serif's tip), and the share of its length narrower
    /// than the document's narrow width.
    Satin(Option<(f64, f64, f64)>),
    /// Whether a fill would sew well as satin (see [`sews_as_satin`]).
    SewsAsSatin(bool),
}

/// `measure`'s result for a shape's geometry (and `settings`, when they
/// matter), from the last time it was asked if it was.
fn facts(geometry: &Geometry, settings: Option<u64>, measure: impl FnOnce() -> Facts) -> Facts {
    use std::hash::{Hash, Hasher};
    static MEMO: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<u64, Facts>>> =
        std::sync::OnceLock::new();
    let key = {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        crate::design::geometry_key(geometry).hash(&mut h);
        settings.hash(&mut h);
        h.finish()
    };
    let memo = MEMO.get_or_init(Default::default);
    if let Some(f) = memo.lock().ok().and_then(|m| m.get(&key).copied()) {
        return f;
    }
    let f = measure();
    if let Ok(mut m) = memo.lock() {
        if m.len() > 4096 {
            m.clear();
        }
        m.insert(key, f);
    }
    f
}

/// What a fill's facts were measured with: they're measured again when
/// the person's limits change.
fn fill_facts_key(lim: &crate::limits::Limits) -> u64 {
    lim.smallest_letters.to_bits().rotate_left(17) ^ lim.narrowest_gap.to_bits()
}

fn satin_facts_key(tag: u8, s: &Shape, opt: &PlanOptions) -> u64 {
    let (narrow_satin, widest) = (opt.limits.narrowest_satin, opt.limits.widest_satin);
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    tag.hash(&mut h);
    s.outline.hash(&mut h);
    s.part.hash(&mut h);
    s.joined.hash(&mut h);
    s.params.hash_canonical(&mut h);
    s.satin_guides.hash(&mut h);
    let ns = if narrow_satin == 0.0 { 0.0f64.to_bits() } else { narrow_satin.to_bits() };
    ns.hash(&mut h);
    widest.to_bits().hash(&mut h);
    h.finish()
}

/// How wide satin shape `s` is: its widest and mean width, mm, and the
/// share of its length that's too narrow (see [`Facts::Satin`]). None if
/// nothing of it is a column.
fn satin_widths(s: &Shape, opt: &PlanOptions) -> Option<(f64, f64, f64)> {
    let settings = satin_facts_key(1, s, opt);
    let found = facts(&s.geometry, Some(settings), || {
        // Each width across a column with the length of column it stands
        // for (mm, mm): a long stem counts for more than a serif's short
        // tip.
        let widths: Vec<(f64, f64)> = satin_rails(s)
            .iter()
            .filter_map(|r| r.as_ref().ok())
            .flat_map(|r| {
                let pairs = satin::pairs(r, 10.0);
                let len = (polyline_length(&r.a) + polyline_length(&r.b)) / 20.0;
                let each = len / pairs.len().max(1) as f64;
                pairs.into_iter().map(move |(a, b)| (a.dist(b) / 10.0, each))
            })
            .collect();
        let total: f64 = widths.iter().map(|w| w.1).sum();
        Facts::Satin((!widths.is_empty() && total > 0.0).then(|| {
            let narrow: f64 = widths
                .iter()
                .filter(|w| w.0 < opt.limits.narrowest_satin)
                .map(|w| w.1)
                .sum();
            (
                widths.iter().map(|w| w.0).fold(0.0, f64::max),
                widths.iter().map(|w| w.0 * w.1).sum::<f64>() / total,
                narrow / total,
            )
        }))
    });
    match found {
        Facts::Satin(w) => w,
        _ => None,
    }
}

/// Whether the plan has no stitches at all for object `i` of its shapes:
/// one that's there to be sewn, not hidden under what's on top of it, nor
/// one whose stitches were all taken out by hand.
fn sews_nothing(s: &Shape, i: usize, design: &Design) -> bool {
    /// A path with no size (units) is a stray point, not an object.
    const STRAY: f64 = 0.1;
    let b = || geometry_bounds(s);
    design.per_shape.get(i) == Some(&0)
        && design.sew_order.contains(&i)
        && !design.covered.get(i).copied().unwrap_or(false)
        && s.stitches.is_none()
        && b().width().max(b().height()) > STRAY
}

/// Whether a planner's note says why it sewed nothing of an object.
fn says_why_unsewn(note: &str) -> bool {
    [
        "Couldn't",
        "Pattern skipped",
        "The motif has no lines",
        "Part of this shape is too small to fill with yarn",
        "This photo isn't sewn",
    ]
    .iter()
    .any(|said| note.starts_with(said))
}

/// How wide (mm) a filled shape with no stitches is where it's widest, if
/// it's for being so narrow that there are none, and Run would sew it: as
/// wide as a rectangle with its area and as far round. (A motif may be too
/// big for any shape; and a speck too small for Run isn't told to use it.)
fn unfilled_width(s: &Shape) -> Option<f64> {
    /// Run sews a line round a ring this far across, units.
    const RUNS: f64 = 2.0;
    let Geometry::Fill { rings, rule } = &s.geometry else { return None };
    let b = ring_bounds(rings);
    if s.params.kind == Some(Kind::Motif) || !b.width().max(b.height()).is_finite() {
        return None;
    }
    let across = |r: &Polyline| {
        let b = ring_bounds(std::slice::from_ref(r));
        b.width().max(b.height())
    };
    if rings.iter().map(across).fold(0.0, f64::max) < RUNS {
        return None;
    }
    let width = |c: &Vec<Polyline>| {
        let round: f64 = c.iter().map(|r| polyline_length(r) + r[r.len() - 1].dist(r[0])).sum();
        let holes: f64 = c[1..].iter().map(|r| crate::boolean::ring_area(r)).sum();
        let area = (crate::boolean::ring_area(&c[0]) - holes).max(0.0);
        (round - (round * round - 16.0 * area).max(0.0).sqrt()) / 4.0
    };
    let widest = satin::components(rings, *rule).iter().map(width).fold(0.0, f64::max);
    Some(widest / 10.0)
}

/// Whether fill `s` would sew well as satin: all of it in columns, none
/// too wide, and not too much of it too narrow. (Satin isn't suggested
/// where it would have a warning of its own: changed to it and back, each
/// said to use the other.)
pub fn sews_as_satin(s: &Shape, opt: &PlanOptions) -> bool {
    // (Its stitches are given: another type wouldn't change them.)
    if s.is_stitched_area() {
        return false;
    }
    let settings = satin_facts_key(2, s, opt);
    let found = facts(&s.geometry, Some(settings), || {
        let mut satin = s.clone();
        satin.params.kind = Some(Kind::Satin);
        let wide_enough = satin_widths(&satin, opt)
            .is_some_and(|(max, _, share)| max <= opt.limits.widest_satin && share < NARROW_PART);
        Facts::SewsAsSatin(wide_enough && satin_rails(&satin).iter().all(|r| r.is_ok()))
    });
    matches!(found, Facts::SewsAsSatin(true))
}

/// Run all checks. `hoop` is the hoop, its size and its shape; `cloth` the
/// cloth's color, for what a thread in the open lies on. (`opt`: the
/// options the design was planned with, for how narrow a satin may be; what
/// overlaps cover comes from the plan itself.)
pub fn check(
    shapes: &[Shape],
    design: &Design,
    opt: &PlanOptions,
    hoop: Option<crate::hoop::Hoop>,
    cloth: [u8; 3],
) -> Vec<Issue> {
    // The travel index and the density grid are independent scans.
    // Retain their original order before the stable sort by severity.
    let mut out = if !design.travels.is_empty() && design.stitch_count() >= 4096 {
        crate::design::in_parallel(vec![false, true], |machine| {
            if machine {
                machine_issues(design, opt)
            } else {
                object_issues(shapes, design, opt, hoop, cloth)
            }
        }).into_iter().flatten().collect::<Vec<_>>()
    } else {
        let mut out = object_issues(shapes, design, opt, hoop, cloth);
        out.extend(machine_issues(design, opt));
        out
    };
    out.sort_by_key(|i| std::cmp::Reverse(i.level));
    out
}

fn object_issues(
    shapes: &[Shape],
    design: &Design,
    opt: &PlanOptions,
    hoop: Option<crate::hoop::Hoop>,
    cloth: [u8; 3],
) -> Vec<Issue> {
    // (The design's stitches indexed once, for whichever checks ask.)
    let index: OnceCell<Option<StitchIndex>> = OnceCell::new();
    let mut out = Vec::new();

    // Travel that shows: running stitch over stitches already sewn, with
    // nothing sewn later to cover it. (The planner keeps travel out of
    // sight; this is what it couldn't, measured from the stitches.)
    static TRAVEL_DEBUG: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let travel_debug = *TRAVEL_DEBUG.get_or_init(|| std::env::var_os("ZIGZAG_TRAVEL_DEBUG").is_some());
    // (Per object: the stitches it crosses, and where the most of them
    // are crossed at once.)
    let mut shows: Vec<(usize, usize, P, usize)> = Vec::new();
    if !opt.over_sewn || travel_debug {
        for e in exposed_travel_with(design, &index) {
            if travel_debug {
                eprintln!(
                    "exposed: shape {} {:?} {:.1} mm over {} rows at ({:.1}, {:.1})",
                    e.shape,
                    e.how,
                    e.mm,
                    e.rows,
                    e.at.x / 10.0,
                    e.at.y / 10.0
                );
            }
            // (A few rows at an edge is a hop, and travel along the rows
            // crosses hardly any: neither is worth a line.)
            if e.rows < EXPOSED_ROWS {
                continue;
            }
            // (Nor what a trim setting sews in sight by choice: a gap sewn
            // across by Connect, or anything with Sew over fill on. Those
            // lines are the person's trade for fewer cuts, not a fault.)
            if opt.over_sewn || e.how == crate::design::TravelHow::Open {
                continue;
            }
            // (Nor a short way inside a fill that fades. What's under it is
            // left whole, since it shows through, so its travel lies on those
            // rows wherever it goes, as its own rows do, in the same thread:
            // a hop along its edge is lost among them. A long way across
            // where its rows are far apart is still a line of its own.)
            if e.mm < FADE_SHOWS_MM
                && shapes
                    .get(e.shape)
                    .is_some_and(|s| s.params.fill_opens())
            {
                continue;
            }
            match shows.iter_mut().find(|t| t.0 == e.shape) {
                Some(t) => {
                    t.1 += e.rows;
                    if e.rows > t.3 {
                        (t.2, t.3) = (e.at, e.rows);
                    }
                }
                None => shows.push((e.shape, e.rows, e.at, e.rows)),
            }
        }
    }
    for (shape, rows, at, _) in shows {
        out.push(Issue {
            shape: Some(shape),
            level: Level::Info,
            message: say!(SHOWS, n = rows),
            at: Some(at),
        });
    }

    // A way drawn by hand that shows: sewn as drawn, whatever's around it
    // now. (Its ends are where the objects begin and end as planned now,
    // and what it lies on can have changed since it was drawn.)
    for t in route_seen_with(design, cloth, &index) {
        if t.seen_mm < ROUTE_SHOWS_MM {
            continue;
        }
        // (Where: the middle of the piece of it that stands out most.)
        let at = t
            .pieces
            .iter()
            .max_by(|a, b| a.2.total_cmp(&b.2))
            .map(|&(a, b, _)| (a + b) * 0.5);
        let (seen, all) = (dp(t.seen_mm, 0), dp(t.mm, 0));
        let message = if t.cloth_mm >= TRAVEL_SEEN_MM {
            say!(ROUTE_BARE, seen = seen, all = all, bare = dp(t.cloth_mm, 0))
        } else {
            say!(ROUTE, seen = seen, all = all)
        };
        out.push(Issue {
            shape: Some(t.shape),
            level: Level::Info,
            message,
            at,
        });
    }

    let mut add = |shape, at, level, message| {
        out.push(Issue {
            shape,
            level,
            message,
            at,
        })
    };

    if let Some(hoop) = hoop {
        let (w, h) = (hoop.w, hoop.h);
        let b = design.bounds();
        if !b.is_empty() {
            let (bw, bh) = (b.width() / 10.0, b.height() / 10.0);
            // Against the stitches themselves in a hoop with a shape: they
            // can stay inside a round one while their box's empty corners
            // fall outside it.
            let pts = design.reach_in(&hoop);
            let room = hoop.room_over(&pts);
            let clearance = opt.limits.hoop_room;
            if room < -crate::hoop::SLACK {
                // (Centred, does it fit? If so it's only off-centre; if
                // not, it's too big — for the hoop's shape, when its
                // corners are rounded off or it's round.)
                if hoop.holds(&pts, 0.0, false) {
                    add(None, None, Level::Error, say!(OFF_CENTER));
                } else {
                    let turned = hoop.holds(&pts, 0.0, true);
                    let (w_is, h_is) = (dp(bw, 1), dp(bh, 1));
                    let (hoop_w, hoop_h) = (dp(w, 0), dp(h, 0));
                    let message = if bw > w + 0.005 || bh > h + 0.005 {
                        if turned {
                            say!(TOO_BIG_TURN, w = w_is, h = h_is, hoop_w = hoop_w, hoop_h = hoop_h)
                        } else {
                            say!(TOO_BIG, w = w_is, h = h_is, hoop_w = hoop_w, hoop_h = hoop_h)
                        }
                    } else if turned {
                        say!(CORNER_OUT_TURN)
                    } else {
                        say!(CORNER_OUT)
                    };
                    add(None, None, Level::Error, message);
                }
            } else if room < clearance {
                // Fits: how close does it come to the edge? Turned, would it
                // leave the room?
                let quarter: Vec<_> = pts.iter().map(|&(x, y)| (-y, x)).collect();
                let turned = hoop.room_over(&quarter) >= clearance;
                let (room, limit) = (dp(room.max(0.0), 1), dp(clearance, 0));
                let message = if turned {
                    say!(EDGE_TURN, room = room, limit = limit)
                } else {
                    say!(EDGE, room = room, limit = limit)
                };
                add(None, None, Level::Info, message);
            }
        }
    }

    for (i, s) in shapes.iter().enumerate() {
        let kind = s.params.kind.unwrap_or(Kind::Fill);
        if kind == Kind::Skip || s.params.hidden() {
            continue;
        }
        let unsewn = sews_nothing(s, i, design);
        // Planner notes say what it did instead (e.g. filled part of a satin): informational.
        for (si, note) in &design.notes {
            if *si == i {
                // An object the planner had to leave out is a warning, and
                // so is one sewn in another stitch type than it's set to.
                let level = if unsewn && says_why_unsewn(note)
                    || note.starts_with("Couldn't") || note.starts_with(SAID_FILLED) || note.starts_with(SAID_SATIN_GUIDES) {
                    Level::Warning
                } else {
                    Level::Info
                };
                add(Some(i), None, level, note.clone());
            }
        }
        // Nothing sewn of it at all, and that not said yet.
        if unsewn {
            if !design.notes.iter().any(|(si, note)| *si == i && says_why_unsewn(note)) {
                // (A hair's width isn't none.)
                let mm = |v: f64| dp(v, if v < 0.1 { 2 } else { 1 });
                let message = match unfilled_width(s) {
                    Some(width) => say!(TOO_SMALL, size = mm(width)),
                    None => {
                        let b = geometry_bounds(s);
                        let size = format!("{} × {} mm", mm(b.width() / 10.0), mm(b.height() / 10.0));
                        say!(NOT_SEWN, error = size)
                    }
                };
                add(Some(i), None, Level::Warning, message);
            }
            continue;
        }
        match (&s.geometry, kind) {
            (Geometry::Fill { rings, rule }, Kind::Fill) => {
                if design.covered.get(i).copied().unwrap_or(false) {
                    add(
                        Some(i),
                        None,
                        Level::Info,
                        say!(COVERED),
                    );
                    continue;
                }
                let b = ring_bounds(rings);
                let (w, h) = (b.width() / 10.0, b.height() / 10.0);
                let lim = &opt.limits;
                if w.max(h) < lim.smallest_fill {
                    add(
                        Some(i),
                        None,
                        Level::Warning,
                        say!(TOO_SMALL, size = dp(w.max(h), 1)),
                    );
                    continue;
                }
                let Facts::Fill {
                    parts,
                    small_parts,
                    big_parts,
                    in_a_row,
                    narrow_gap,
                } = facts(&s.geometry, Some(fill_facts_key(lim)), || {
                    let comps = satin::components(rings, *rule);
                    // (Letters are counted by what can be sewn of them, not
                    // the specks an outline crossing itself leaves.)
                    let letters: Vec<Bounds> = comps
                        .iter()
                        .map(|c| ring_bounds(c))
                        .filter(|b| b.width().max(b.height()) >= SPECK)
                        .collect();
                    Facts::Fill {
                        parts: letters.len(),
                        small_parts: letters
                            .iter()
                            .filter(|b| b.height() < lim.smallest_letters * 10.0)
                            .count(),
                        big_parts: letters
                            .iter()
                            .filter(|b| b.width().min(b.height()) > PICTURE_PART * lim.smallest_letters * 10.0)
                            .count(),
                        in_a_row: most_in_a_row(&letters, lim.smallest_letters * 10.0),
                        narrow_gap: comps
                            .iter()
                            .flat_map(|c| c.iter().skip(1))
                            .find(|hole| narrow_hole(hole, lim.narrowest_gap * 10.0))
                            .map(|hole| ring_bounds(std::slice::from_ref(hole)).center()),
                    }
                })
                else {
                    continue;
                };
                // (Not where one of its parts is a shape far bigger than
                // letters, both ways: a traced lip with crumbs round it
                // is a picture. A joined-up word is long but short.)
                // Nor where no three of them sit side by side in a row, as
                // letters do: a traced highlight's spots and specks are
                // scattered.
                if parts >= 3 && small_parts * 2 > parts && big_parts == 0 && in_a_row >= 3 {
                    add(
                        Some(i),
                        None,
                        Level::Warning,
                        say!(SMALL_TYPE, limit = lim.smallest_letters),
                    );
                } else if w.min(h) < lim.narrowest_fill && sews_as_satin(s, opt) {
                    // (Small, but a dot or a sliver that satin would be
                    // thin and ragged on is best as the fill it is.)
                    add(
                        Some(i),
                        None,
                        Level::Warning,
                        say!(NARROW_FILL, size = dp(w.min(h), 1)),
                    );
                }
                if narrow_gap.is_some() {
                    add(
                        Some(i),
                        narrow_gap,
                        Level::Warning,
                        say!(GAP, limit = lim.narrowest_gap),
                    );
                }
            }
            // (Not one whose stitches are given: they aren't sewn by its
            // columns. A stitch too long is found in the stitches.)
            (_, Kind::Satin) if !s.is_stitched_area() => {
                let Some((max, mean, share)) = satin_widths(s, opt) else {
                    continue;
                };
                match s.params.satin_split() {
                    // (However its splitting is set: a filled shape's
                    // column that wide is sewn in rows.)
                    _ if max > satin::AUTO_MAX_WIDTH / 10.0
                        && matches!(s.geometry, Geometry::Fill { .. }) =>
                    {
                        add(
                            Some(i),
                            None,
                            Level::Info,
                            say!(SATIN_ROWS, max = dp(max, 1), limit = dp(satin::AUTO_MAX_WIDTH / 10.0, 0)),
                        )
                    }
                    Some(split) if max > split => add(
                        Some(i),
                        None,
                        Level::Info,
                        say!(SATIN_SPLIT, max = dp(max, 1), split = dp(split, 1)),
                    ),
                    None if max > opt.limits.widest_satin => add(
                        Some(i),
                        None,
                        Level::Warning,
                        say!(SATIN_LONG, max = dp(max, 1), limit = opt.limits.widest_satin),
                    ),
                    // (Split, but only past a width over the limit: its
                    // stitches between the two are sewn whole.)
                    Some(split) if max > opt.limits.widest_satin => add(
                        Some(i),
                        None,
                        Level::Warning,
                        say!(SATIN_LONG_SPLIT, max = dp(max, 1), limit = opt.limits.widest_satin, split = dp(split, 1)),
                    ),
                    _ => {}
                }
                if share >= NARROW_ALL {
                    add(
                        Some(i),
                        None,
                        Level::Warning,
                        say!(SATIN_THIN, mean = dp(mean, 1)),
                    );
                } else if share >= NARROW_PART {
                    // Wide enough in places, the thick strokes say: Run
                    // would lose them. What's thin is the drawing's.
                    let (share, limit) = (dp(share * 100.0, 0), dp(opt.limits.narrowest_satin, 1));
                    add(
                        Some(i),
                        None,
                        Level::Warning,
                        if crate::document::has_type_tokens(&s.id) {
                            say!(THIN_LETTERS, share = share, limit = limit)
                        } else {
                            say!(THIN_PARTS, share = share, limit = limit)
                        },
                    );
                }
            }
            _ => {}
        }
    }
    out
}

/// Satin under the narrow width for this share of its length (or more):
/// it's a line, and Run sews it better.
const NARROW_ALL: f64 = 0.8;
/// For this share: wide in places, too thin to look right in others.
const NARROW_PART: f64 = 0.25;

/// The most of `parts` (their boxes) that follow one another in a row, as
/// a line of letters does, found the way text lines are: each beside the
/// last (starting past its middle), sharing at least half the height of
/// the shorter, and no further from it than one and a half of the
/// taller's height (a word space is under one), or `letter` (units), the
/// height small lettering is under (dots and stops are small for their
/// gaps). Text set round a curve still is, a pair at a time.
fn most_in_a_row(parts: &[Bounds], letter: f64) -> usize {
    // (No more than a page of text is looked at: it's letters long before.)
    let mut boxes: Vec<&Bounds> = parts.iter().take(2_000).collect();
    boxes.sort_by(|a, b| a.min.x.total_cmp(&b.min.x));
    let follows = |a: &Bounds, b: &Bounds| {
        let shared = a.max.y.min(b.max.y) - a.min.y.max(b.min.y);
        b.min.x >= a.center().x
            && shared >= 0.5 * a.height().min(b.height())
            && b.min.x - a.max.x <= (1.5 * a.height().max(b.height())).max(letter)
    };
    let mut most = vec![1usize; boxes.len()];
    for i in 0..boxes.len() {
        for j in 0..i {
            if most[j] + 1 > most[i] && follows(boxes[j], boxes[i]) {
                most[i] = most[j] + 1;
            }
        }
    }
    most.into_iter().max().unwrap_or(0)
}
/// A part of a fill this many times the smallest letters' height, across
/// and up, is a shape of a picture, not a letter.
const PICTURE_PART: f64 = 3.0;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::design::plan;
    use crate::geom::{FillRule, P};
    use crate::params::Params;
    use crate::svg::Part;

    fn shape(geometry: Geometry, kind: Kind) -> Shape {
        Shape {
            id: String::new(),
            part: Part::Fill,
            label: String::new(),
            color: [0, 0, 0],
            paint: [0, 0, 0],
            geometry,
            params: Params {
                kind: Some(kind),
                ..Params::default()
            },
            uid: 0,
            groups: Vec::new(),
            outline: false,
            origin: P::default(),
            joined: Vec::new(),
            stitches: None,
            photo: None,
            satin_guides: None,
            layered: Vec::new(),
        }
    }

    fn rect(x: f64, y: f64, w: f64, h: f64) -> Polyline {
        vec![
            P::new(x, y),
            P::new(x + w, y),
            P::new(x + w, y + h),
            P::new(x, y + h),
        ]
    }

    /// An ignored issue stays ignored as its count goes from one to more,
    /// and keys saved worded as for more still match.
    #[test]
    fn ignore_key_holds_from_one_to_more() {
        let issue = |message: String| Issue { shape: None, level: Level::Warning, message, at: None };
        let short = |n: usize| {
            issue(say!(TOO_SHORT, n = n, limit = 0.3, worst = 0.1, x = 1.5, y = -2.0))
        };
        assert_eq!(issue_key(&short(1), &[]), issue_key(&short(3), &[]));
        assert_eq!(issue_key(&short(1), &[]), ":# stitch too short");
        let pieces = |n: usize| {
            issue(say!(HARD_TO_TRIM, n = n, few = 3, limit = 1.0, worst = 0.5, x = 0, y = 0))
        };
        assert_eq!(issue_key(&pieces(1), &[]), issue_key(&pieces(4), &[]));
        assert_eq!(issue_key_now("rect1:# stitches too short"), "rect1:# stitch too short");
        assert_eq!(issue_key_now("rect1:# stitch too short"), "rect1:# stitch too short");
        assert_eq!(issue_key_now(":Close to the hoop's edge"), ":Close to the hoop's edge");
    }

    #[test]
    fn satin_fallback_headings_are_localized_for_display() {
        crate::i18n::set_thread_language(Some("pt_BR"));
        let fill = display_message("Sewn as a fill, not satin: diagnostic detail.").into_owned();
        let guides = display_message("Some satin guides aren't used: diagnostic detail.")
            .into_owned();
        crate::i18n::set_thread_language(None);
        assert_eq!(fill, "Bordado como preenchimento, não cetim: diagnostic detail.");
        assert_eq!(guides, "Algumas guias de cetim não são usadas: diagnostic detail.");
    }

    fn issues(shapes: &[Shape], hoop: Option<crate::hoop::Hoop>) -> Vec<Issue> {
        let opt = PlanOptions::default();
        let d = plan("t", shapes, &opt);
        check(shapes, &d, &opt, hoop, opt.cloth)
    }

    /// A comb that fades, over a square: the comb's travel from tooth to
    /// tooth lies on the square's rows, which aren't cut away under it.
    fn faded_comb(fade: &str) -> Vec<Shape> {
        let svg = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="90mm" height="90mm" viewBox="0 0 90 90">
<rect id="under" x="0" y="0" width="90" height="90" fill="#203060"/>
<path id="comb {fade} angle=55" fill="#c03030" d="M10 10 H80 V80 H65 V25 H53 V80 H38 V25 H25 V80 H10 Z"/>
</svg>"##
        );
        crate::svg::load(svg.as_bytes()).unwrap()
    }

    #[test]
    fn a_messages_brief_is_what_its_about() {
        for (message, want) in [
            (
                "Needle holes bunched in 1 spot: 8 or more fall within 0.2 mm of each other (up to 8, at -0.7, -16.3 mm). That many",
                "Needle holes bunched in 1 spot",
            ),
            ("35% of this satin is under 1.0 mm wide (thin strokes and points): it sews thin", "35% of this satin is under 1.0 mm wide"),
            ("Looks like small lettering (under 4 mm tall). Fill won't read.", "Looks like small lettering"),
            ("Has a gap under 1 mm wide; thread will close it up.", "Has a gap under 1 mm wide"),
            ("Part (of it: this) and more.", "Part and more"),
            ("No end", "No end"),
            ("(All in brackets.)", "(All in brackets.)"),
            ("", ""),
        ] {
            assert_eq!(brief(message), want);
        }
    }

    #[test]
    fn a_hop_inside_a_fill_that_fades_isnt_travel_that_shows() {
        let shapes = faded_comb("fade=-94");
        let opt = PlanOptions::default();
        let d = plan("t", &shapes, &opt);
        // The hop is there, across the square's rows, and short.
        let hops: Vec<Exposed> = exposed_travel(&d)
            .into_iter()
            .filter(|e| e.shape == 1 && e.rows >= EXPOSED_ROWS)
            .collect();
        assert!(!hops.is_empty(), "{:?}", exposed_travel(&d));
        assert!(hops.iter().all(|e| e.mm < FADE_SHOWS_MM), "{hops:?}");
        let said = check(&shapes, &d, &opt, None, opt.cloth);
        assert!(
            said.iter()
                .all(|i| !i.message.contains("rows of stitches already sewn")),
            "{:?}",
            said.iter().map(|i| &i.message).collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_satin_too_wide_to_be_one_is_a_warning_that_its_filled() {
        // A 30 mm square set to Satin: no column sews that, so it's filled.
        // Set to one type and sewn in another is a warning, and says the
        // width satin stops at.
        let blob = shape(
            Geometry::Fill {
                rings: vec![rect(0.0, 0.0, 300.0, 300.0)],
                rule: FillRule::NonZero,
            },
            Kind::Satin,
        );
        let i = issues(&[blob], None);
        let said: Vec<_> = i.iter().filter(|x| x.message.starts_with(SAID_FILLED)).collect();
        assert_eq!(said.len(), 1, "{i:?}");
        assert_eq!(said[0].level, Level::Warning);
        assert_eq!(brief(&said[0].message), SAID_FILLED);
    }

    /// Satin's suggested for a narrow fill only where it wouldn't have a
    /// warning itself: an eye's highlight and a thin shadow had one as a
    /// fill (use Satin) and another as satin (use Run).
    #[test]
    fn satin_is_suggested_only_where_it_sews_well() {
        let of = |ring: Polyline, kind: Kind| {
            shape(Geometry::Fill { rings: vec![ring], rule: FillRule::NonZero }, kind)
        };
        let oval = |w: f64, h: f64| -> Polyline {
            (0..48)
                .map(|k| {
                    let a = k as f64 / 48.0 * std::f64::consts::TAU;
                    P::new(w / 2.0 * a.cos(), h / 2.0 * a.sin())
                })
                .collect()
        };
        // A crescent, `thick` at its middle and to a point at each end.
        let sliver = |long: f64, thick: f64| -> Polyline {
            let at = |t: f64, side: f64| {
                let bow = (t * std::f64::consts::PI).sin();
                P::new(t * long, bow * (long * 0.15 + side * thick / 2.0))
            };
            let mut ring: Polyline = (0..=20).map(|k| at(k as f64 / 20.0, 1.0)).collect();
            ring.extend((1..20).rev().map(|k| at(k as f64 / 20.0, -1.0)));
            ring
        };
        let suggested = |ring: &Polyline| {
            issues(&[of(ring.clone(), Kind::Fill)], None)
                .iter()
                .any(|x| x.message.contains("Satin looks cleaner"))
        };
        // Dots, and slivers thinner than a satin sews well: not.
        for ring in [oval(18.0, 18.0), oval(20.0, 15.0), sliver(56.0, 5.0), sliver(80.0, 6.0)] {
            assert!(!suggested(&ring), "{:?}", ring_bounds(std::slice::from_ref(&ring)));
        }
        // Bars it does sew well: still.
        for (w, h) in [(200.0, 15.0), (60.0, 20.0), (15.0, 100.0)] {
            assert!(suggested(&rect(0.0, 0.0, w, h)), "{w} x {h}");
        }
        // And whatever it's suggested for has no warning as satin.
        let mut tried = 0;
        for long in [15.0, 25.0, 40.0, 80.0, 150.0] {
            for thick in [4.0, 8.0, 12.0, 16.0, 20.0, 24.0] {
                for ring in [oval(long, thick), sliver(long, thick), rect(0.0, 0.0, long, thick)] {
                    if suggested(&ring) {
                        tried += 1;
                        let now = issues(&[of(ring, Kind::Satin)], None);
                        assert!(
                            now.iter().all(|x| x.level < Level::Warning),
                            "{long} x {thick}: {now:?}"
                        );
                    }
                }
            }
        }
        assert!(tried > 10, "{tried}");
    }

    #[test]
    fn flags_narrow_fill_and_small_lettering() {
        let narrow = shape(
            Geometry::Fill {
                rings: vec![rect(0.0, 0.0, 200.0, 15.0)],
                rule: FillRule::NonZero,
            },
            Kind::Fill,
        );
        let i = issues(&[narrow], None);
        assert!(
            i.iter().any(|x| x.message.contains("Satin looks cleaner")),
            "{i:?}"
        );

        let letters: Vec<Polyline> = (0..5)
            .map(|k| rect(k as f64 * 30.0, 0.0, 20.0, 30.0))
            .collect();
        let text = shape(
            Geometry::Fill {
                rings: letters,
                rule: FillRule::NonZero,
            },
            Kind::Fill,
        );
        let i = issues(&[text], None);
        assert!(
            i.iter().any(|x| x.message.contains("small lettering")),
            "{i:?}"
        );
    }

    /// A traced lip: one big shape and the crumbs round it, more of them
    /// than of it. A picture, not small lettering.
    #[test]
    fn a_big_shape_with_crumbs_isnt_small_lettering() {
        let mut lip = vec![rect(0.0, 0.0, 480.0, 500.0)];
        lip.extend((0..4).map(|k| rect(500.0 + k as f64 * 20.0, 0.0, 10.0, 10.0)));
        let traced = shape(Geometry::Fill { rings: lip, rule: FillRule::NonZero }, Kind::Fill);
        let i = issues(&[traced], None);
        assert!(!i.iter().any(|x| x.message.starts_with(SAID_SMALL_TYPE)), "{i:?}");
    }

    /// A traced highlight: a few spots and specks scattered over the
    /// picture (these are a lip highlight's, mm), none three in a row.
    #[test]
    fn scattered_spots_arent_small_lettering() {
        let spot = |x: f64, y: f64, w: f64, h: f64| rect(x * 10.0, y * 10.0, w * 10.0, h * 10.0);
        let highlight = vec![spot(23.4, 39.2, 6.2, 3.6), spot(41.8, 26.2, 5.0, 2.6), spot(31.2, 42.0, 1.4, 1.8)];
        let specks = vec![
            spot(42.2, 26.2, 4.2, 1.2),
            spot(44.8, 26.4, 2.2, 1.7),
            spot(31.4, 42.2, 1.4, 1.6),
            spot(24.2, 41.0, 2.2, 0.9),
            spot(41.8, 27.4, 0.5, 1.2),
        ];
        for rings in [highlight, specks] {
            let traced = shape(Geometry::Fill { rings, rule: FillRule::NonZero }, Kind::Fill);
            let i = issues(&[traced], None);
            assert!(!i.iter().any(|x| x.message.starts_with(SAID_SMALL_TYPE)), "{i:?}");
        }
        // Letters round a curve still are.
        let arc: Vec<Polyline> = (0..6).map(|k| rect(k as f64 * 25.0, (k as f64 * 0.6).powi(2) * 5.0, 18.0, 30.0)).collect();
        let curved = shape(Geometry::Fill { rings: arc, rule: FillRule::NonZero }, Kind::Fill);
        assert!(issues(&[curved], None).iter().any(|x| x.message.starts_with(SAID_SMALL_TYPE)));
    }

    #[test]
    fn specks_beside_a_shape_arent_small_lettering() {
        // A big shape with the specks a distorted outline leaves where it
        // crosses itself: single points, and a crumb under 0.3 mm.
        let says = |rings: Vec<Polyline>| {
            let s = shape(Geometry::Fill { rings, rule: FillRule::NonZero }, Kind::Fill);
            issues(&[s], None).iter().any(|x| x.message.contains("small lettering"))
        };
        let point = |x: f64, y: f64| vec![P::new(x, y); 5];
        assert!(!says(vec![
            rect(0.0, 0.0, 400.0, 400.0),
            point(500.0, 0.0),
            point(500.0, 400.0),
            rect(500.0, 200.0, 2.0, 2.0),
        ]));
        // Letters with specks among them are still letters, and so are dots.
        let mut letters: Vec<Polyline> = (0..3).map(|k| rect(k as f64 * 30.0, 0.0, 20.0, 30.0)).collect();
        letters.extend([point(200.0, 0.0), point(210.0, 0.0)]);
        assert!(says(letters));
        assert!(says(vec![
            rect(0.0, 0.0, 10.0, 45.0),
            rect(30.0, 0.0, 5.0, 5.0),
            rect(50.0, 0.0, 5.0, 5.0),
        ]));
    }

    #[test]
    fn a_satin_thin_only_in_places_isnt_told_to_be_a_run() {
        // A two-rail satin widening from 0.4 to 2.4 mm: under 1 mm for its
        // first 30%, as a serif face's hairlines are beside its stems.
        let mut wedge = shape(
            Geometry::Stroke {
                lines: vec![
                    (vec![P::new(0.0, 0.0), P::new(300.0, 0.0)], false),
                    (vec![P::new(0.0, 4.0), P::new(300.0, 24.0)], false),
                ],
                width: 0.0,
            },
            Kind::Satin,
        );
        wedge.part = Part::Stroke;
        let opt = PlanOptions::default();
        let d = plan("t", std::slice::from_ref(&wedge), &opt);
        let issues = check(std::slice::from_ref(&wedge), &d, &opt, None, opt.cloth);
        let narrow: Vec<&str> = issues
            .iter()
            .map(|x| x.message.as_str())
            .filter(|m| m.starts_with(SAID_SATIN_THIN) || m.contains("% of this satin"))
            .collect();
        assert_eq!(narrow.len(), 1, "{narrow:?}");
        assert!(!narrow[0].contains("Use Run"), "{}", narrow[0]);
        assert!(narrow[0].contains("% of this satin is under 1.0 mm"), "{}", narrow[0]);
    }

    #[test]
    fn every_issue_found_links_to_a_section_of_the_guide() {
        // What the checks say of a few designs with something wrong.
        let thin = shape(
            Geometry::Stroke { lines: vec![(vec![P::new(0.0, 0.0), P::new(300.0, 0.0)], false)], width: 6.0 },
            Kind::Satin,
        );
        let mut wide = shape(
            Geometry::Stroke { lines: vec![(vec![P::new(0.0, 0.0), P::new(300.0, 0.0)], false)], width: 90.0 },
            Kind::Satin,
        );
        wide.params.split = Some(0.0);
        let opt = PlanOptions::default();
        let mut said = Vec::new();
        for s in [thin, wide] {
            let d = plan("t", std::slice::from_ref(&s), &opt);
            said.extend(check(std::slice::from_ref(&s), &d, &opt, Some(crate::hoop::Hoop::rect(10.0, 10.0)), opt.cloth));
        }
        assert!(said.len() >= 3, "{said:?}");
        for i in &said {
            let id = guide_for(i).unwrap_or_else(|| panic!("no section for {:?}", i.message));
            assert!(GUIDE_SECTIONS.contains(&id), "{id}");
        }
        let mut ids = GUIDE_SECTIONS.to_vec();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), GUIDE_SECTIONS.len());
        assert_eq!(guide_url_in("too-big", "pt_BR"), "https://zigzag.diy/pt/guides/issues/#too-big");
        assert_eq!(guide_url_in("too-big", "hi"), "https://zigzag.diy/hi/guides/issues/#too-big");
        assert_eq!(guide_url_in("too-big", "en"), "https://zigzag.diy/guides/issues/#too-big");
    }

    #[test]
    fn how_narrow_a_satin_may_be_is_the_documents_to_say() {
        // A 0.9 mm column: under the usual 1 mm, so it's warned about.
        let thin = shape(
            Geometry::Stroke {
                lines: vec![(vec![P::new(0.0, 0.0), P::new(300.0, 0.0)], false)],
                width: 9.0,
            },
            Kind::Satin,
        );
        let warned = |narrowest_satin: f64| {
            let opt = PlanOptions {
                limits: crate::limits::Limits {
                    narrowest_satin,
                    ..Default::default()
                },
                ..Default::default()
            };
            let d = plan("t", std::slice::from_ref(&thin), &opt);
            check(std::slice::from_ref(&thin), &d, &opt, None, opt.cloth)
                .iter()
                .any(|x| x.message.contains("too thin to look smooth"))
        };
        assert!(warned(1.0));
        // On a fabric where 0.9 mm sews cleanly, say so and it isn't.
        assert!(!warned(0.8));
        assert!(warned(1.2));
        assert!(!warned(0.0), "0 never warns");
    }

    #[test]
    fn flags_wide_satin_and_hoop_overflow() {
        let mut wide = shape(
            Geometry::Stroke {
                lines: vec![(vec![P::new(0.0, 0.0), P::new(300.0, 0.0)], false)],
                width: 90.0,
            },
            Kind::Satin,
        );
        let i = issues(std::slice::from_ref(&wide), Some(crate::hoop::Hoop::rect(10.0, 10.0)));
        assert_eq!(i[0].level, Level::Error, "hoop overflow sorts first: {i:?}");
        assert!(i.iter().any(|x| x.message.contains("split")));
        wide.params.split = Some(0.0);
        let i = issues(&[wide], None);
        assert!(i.iter().any(|x| x.message.starts_with(SAID_SATIN_LONG)));
    }

    #[test]
    fn hoop_says_when_turning_fits_and_when_the_edge_is_close() {
        let opt = PlanOptions::default();
        // A line of stitches from (-x, -y) to (x, y), centered.
        let across =
            |x: f64, y: f64| sewn(vec![(line(P::new(-x, -y), P::new(x, y), 25.0), false)]);
        let hoop = |d: &Design, w: f64, h: f64| -> Vec<Issue> {
            check(&[], d, &opt, Some(crate::hoop::Hoop::rect(w, h)), [255; 3])
                .into_iter()
                .filter(|i| i.shape.is_none())
                .collect()
        };
        // 160 × 100 mm in a 130 × 180 hoop: too wide, but it fits turned.
        let i = hoop(&across(800.0, 500.0), 130.0, 180.0);
        assert_eq!(i.len(), 1, "{i:?}");
        assert_eq!(i[0].level, Level::Error);
        assert!(i[0].message.contains("Turned a quarter turn, it fits"), "{i:?}");
        // Too big either way round: no such advice.
        let i = hoop(&across(1000.0, 1000.0), 130.0, 180.0);
        assert!(!i[0].message.contains("Turned"), "{i:?}");
        // 98 × 60 mm in a 100 × 100: 1 mm from the edge, and turning
        // doesn't help a square hoop.
        let i = hoop(&across(490.0, 300.0), 100.0, 100.0);
        assert_eq!(i.len(), 1, "{i:?}");
        assert_eq!(i[0].level, Level::Info);
        assert!(i[0].message.starts_with("Close to the hoop's edge: 1.0 mm"), "{i:?}");
        assert!(i[0].message.contains("bigger hoop"), "{i:?}");
        // 128 × 100 mm in a 130 × 180: turned, it has 15 mm each side.
        let i = hoop(&across(640.0, 500.0), 130.0, 180.0);
        assert!(i[0].message.contains("turn it a quarter turn"), "{i:?}");
        // 3 mm or more all round: nothing said.
        assert_eq!(hoop(&across(470.0, 300.0), 100.0, 100.0), []);
    }

    #[test]
    fn a_round_hoop_says_when_a_designs_corners_are_outside_it() {
        let opt = PlanOptions::default();
        let across =
            |x: f64, y: f64| sewn(vec![(line(P::new(-x, -y), P::new(x, y), 25.0), false)]);
        let round = crate::hoop::Hoop::new(91.0, 91.0, crate::hoop::HoopShape::Round);
        let said = |d: &Design| -> Vec<Issue> {
            check(&[], d, &opt, Some(round), [255; 3])
                .into_iter()
                .filter(|i| i.shape.is_none())
                .collect()
        };
        // 80 × 80 mm: its corners are 56.6 mm from the centre, past the
        // 45.5 mm rim. It fits no way round, and the message says why.
        let i = said(&across(400.0, 400.0));
        assert_eq!(i.len(), 1, "{i:?}");
        assert_eq!(i[0].level, Level::Error);
        assert!(i[0].message.starts_with(SAID_CORNER_OUT), "{i:?}");
        assert_eq!(fix_for(&i[0]), Some(Fix::BiggerHoop));
        // 60 × 60 mm: corners 42.4 mm out, 3.1 mm inside the rim.
        assert_eq!(said(&across(300.0, 300.0)), []);
    }

    #[test]
    fn a_rounded_hoop_flags_a_design_in_its_cut_corners() {
        let opt = PlanOptions::default();
        let across =
            |x: f64, y: f64| sewn(vec![(line(P::new(-x, -y), P::new(x, y), 25.0), false)]);
        let rounded = crate::hoop::Hoop::new(100.0, 100.0, crate::hoop::HoopShape::Rounded { radius: 20.0 });
        let said = |d: &Design| -> Vec<Issue> {
            check(&[], d, &opt, Some(rounded), [255; 3])
                .into_iter()
                .filter(|i| i.shape.is_none())
                .collect()
        };
        // 96 × 96 mm: its corners (48, 48) are 25.5 mm from the corner
        // arc's centre at (30, 30), outside the 20 mm arc.
        let i = said(&across(480.0, 480.0));
        assert_eq!(i.len(), 1, "{i:?}");
        assert_eq!(i[0].level, Level::Error);
        assert!(i[0].message.starts_with(SAID_CORNER_OUT), "{i:?}");
        // 60 × 60 mm: corners at (30, 30), 20 mm clear of the arc.
        assert_eq!(said(&across(300.0, 300.0)), []);
    }

    #[test]
    fn empty_corners_of_a_designs_bounding_box_dont_count_as_outside() {
        let opt = PlanOptions::default();
        let rounded = crate::hoop::Hoop::new(100.0, 100.0, crate::hoop::HoopShape::Rounded { radius: 20.0 });
        // A plus: its bounding box is 90 × 90, whose corners (45, 45) are
        // outside the corner arc, but every stitch is on the axes, 5 mm in
        // from the edges.
        let plus = sewn(vec![
            (line(P::new(-450.0, 0.0), P::new(450.0, 0.0), 25.0), false),
            (line(P::new(0.0, -450.0), P::new(0.0, 450.0), 25.0), false),
        ]);
        let said: Vec<Issue> = check(&[], &plus, &opt, Some(rounded), [255; 3])
            .into_iter()
            .filter(|i| i.shape.is_none())
            .collect();
        assert_eq!(said, []);
    }

    #[test]
    fn a_design_pushed_into_a_corner_says_it_fits_once_centred() {
        let opt = PlanOptions::default();
        let rounded = crate::hoop::Hoop::new(225.0, 225.0, crate::hoop::HoopShape::Rounded { radius: 19.0 });
        let said = |d: &Design| -> Vec<Issue> {
            check(&[], d, &opt, Some(rounded), [255; 3])
                .into_iter()
                .filter(|i| i.shape.is_none())
                .collect()
        };
        // 60 × 60 mm centred fits easily.
        let centred = sewn(vec![(line(P::new(-300.0, -300.0), P::new(300.0, 300.0), 25.0), false)]);
        assert_eq!(said(&centred), []);
        // Shifted 50 mm right and up, its top-right corner (110, 110) is
        // 23.3 mm from the corner arc's centre at (93.5, 93.5), 4.3 mm
        // outside the 19 mm arc, though moved to the centre it would fit:
        // an error, fixed by centring it.
        let shifted = sewn(vec![(line(P::new(500.0, 500.0), P::new(1100.0, 1100.0), 25.0), false)]);
        let i = said(&shifted);
        assert_eq!(i.len(), 1, "{i:?}");
        assert_eq!(i[0].level, Level::Error);
        assert_eq!(i[0].message, SAID_OFF_CENTER);
        assert_eq!(fix_for(&i[0]), Some(Fix::Center));
    }

    #[test]
    fn long_uncut_jumps_are_said() {
        let opt = PlanOptions::default();
        let said = |d: &Design, what: &str| {
            machine_issues(d, &opt)
                .into_iter()
                .filter(|i| i.message.starts_with(what))
                .collect::<Vec<_>>()
        };
        let stitches = |at: f64| line(P::new(at, 0.0), P::new(at + 100.0, 0.0), 25.0);
        // A 20 mm move with no cut: a warning. The same move cut, or one
        // of 10 mm, is fine.
        let uncut = sewn(vec![(stitches(0.0), false), (stitches(300.0), false)]);
        let j = said(&uncut, SAID_JUMPS);
        assert_eq!(j.len(), 1, "{j:?}");
        assert_eq!(j[0].level, Level::Warning);
        assert!(
            j[0].message.contains("1 jump over 12.1 mm") && j[0].message.contains("20.0 mm"),
            "{j:?}"
        );
        let cut_first = sewn(vec![(stitches(0.0), false), (stitches(300.0), true)]);
        assert_eq!(said(&cut_first, SAID_JUMPS), []);
        let near = sewn(vec![(stitches(0.0), false), (stitches(200.0), false)]);
        assert_eq!(said(&near, SAID_JUMPS), []);

    }

    /// A design of one thread: each run's points, and whether the thread
    /// is cut before it; all of it object 0's.
    fn sewn(runs: Vec<(Vec<P>, bool)>) -> Design {
        let spans = runs.iter().map(|_| vec![(0, 0)]).collect();
        Design {
            blocks: vec![crate::design::Block {
                color: [0, 0, 0],
                runs: runs
                    .into_iter()
                    .map(|(pts, trim_before)| crate::design::Run { pts, trim_before })
                    .collect(),
            }],
            stitch_shapes: vec![spans],
            ..Default::default()
        }
    }

    #[test]
    #[ignore = "measure a large stitch plan and a distant stray point"]
    fn density_large_design() {
        let mut d = sewn(
            (0..500)
                .map(|y| {
                    let row = (0..=200)
                        .map(|x| P::new(x as f64 * 10., y as f64 * 4.))
                        .collect();
                    (row, true)
                })
                .collect(),
        );
        for distant in [false, true] {
            if distant {
                d.blocks[0].runs.push(crate::design::Run {
                    pts: vec![P::new(1e8, 1e8)],
                    trim_before: true,
                });
            }
            let start = std::time::Instant::now();
            let density = ThreadDensity::of(&d);
            eprintln!(
                "{} stitches, outlier={distant}, {:?}",
                d.stitch_count(),
                start.elapsed()
            );
            assert_eq!(density.peak(), 3.);
        }
    }

    #[test]
    fn density_tiles_match_contiguous_grid_at_edges_and_corners() {
        let mut runs = vec![(vec![P::new(0., 0.), P::new(1., 1.)], false)];
        for _ in 0..28 {
            runs.push((vec![P::new(153., 36.), P::new(162., 43.), P::new(206., 80.)], true));
        }
        let d = sewn(runs);
        let grid = ThreadDensity::of(&d);
        let mut tiles = ThreadDensity::new_grid(Bounds::empty());
        tiles.origin = grid.origin;
        for r in &d.blocks[0].runs {
            for w in r.pts.windows(2) {
                tiles.add(w[0], w[1], w[0].dist(w[1]));
            }
        }
        tiles.finish();
        let ordered = |m: &ThreadDensity| {
            let mut v: Vec<_> = m.cells().collect();
            v.sort_unstable_by_key(|&(x, y, _)| (x, y));
            v
        };
        assert_eq!(ordered(&tiles), ordered(&grid));
        assert_eq!(tiles.peak_at(), grid.peak_at());
        assert!(!grid.excessive(&d, 20.).is_empty());
        assert_eq!(tiles.excessive(&d, 20.), grid.excessive(&d, 20.));
    }

    #[test]
    fn density_across_a_cell_boundary_counts_both_sides() {
        for y in [25., 30.] {
            let row = |h| (vec![P::new(0., h), P::new(40., h)], false);
            let mut runs = vec![row(0.)];
            for _ in 0..12 {
                runs.extend([row(y - 1.), row(y + 1.)]);
            }
            let d = sewn(runs);
            let map = ThreadDensity::of(&d);
            assert_eq!(map.peak(), 24.);
            let issue = machine_issues(&d, &PlanOptions::default())
                .into_iter()
                .find(|i| i.message.starts_with(SAID_THICK))
                .unwrap();
            assert_eq!(issue.at, map.peak_at().map(|v| v.0));
        }
    }

    #[test]
    fn small_spots_only_just_too_thick_are_left_out() {
        let cells = |at: &[(i64, i64)], w: i64, h: i64| -> Vec<((i64, i64), Point)> {
            at.iter().flat_map(|&(x, y)| (0..h).flat_map(move |j| (0..w).map(move |i| ((x + i, y + j), (0, 0, 0))))).collect()
        };
        let kept = |c| ThreadDensity::spots(c, |_| false).len();
        assert_eq!(kept(vec![]), 0);
        // One of them big enough, one not, though there are more in all.
        assert_eq!(kept(cells(&[(0, 0)], 4, 4)), 16);
        assert_eq!(kept(cells(&[(0, 0), (10, 0), (20, 9)], 5, 3)), 0);
        // Touching at a corner, in a U and past the origin: one spot.
        assert_eq!(kept(cells(&[(-3, -3), (0, 0)], 3, 3)), 18);
        let u = [cells(&[(0, 0), (6, 0)], 1, 6), cells(&[(0, 6)], 7, 1)].concat();
        assert_eq!(kept(u), 19);
        let one = |c: Vec<_>| ThreadDensity::spots(c, |cell| cell == (1, 1)).len();
        assert_eq!(one(cells(&[(0, 0), (10, 0)], 3, 3)), 9);
        // Rows over one square millimetre, this many times over each other:
        // 4 mm of thread a time, against a limit of 20.
        let told = |layers: usize| {
            let row = |y: f64| (vec![P::new(0.0, y), P::new(10.0, y)], false);
            let rows = (0..layers).flat_map(|_| [1.0, 4.0, 6.0, 9.0].map(row)).collect();
            machine_issues(&sewn(rows), &PlanOptions::default()).iter().any(|i| i.message.starts_with(SAID_THICK))
        };
        assert!(told(13) && told(7));
        assert!(!told(5));
    }

    #[test]
    fn density_points_to_the_layer_that_took_the_cell_over_the_limit() {
        let layer: Vec<_> = (0..=14)
            .map(|i| P::new(if i % 2 == 0 { 0.0 } else { 9.0 }, 0.0))
            .collect();
        let mut d = sewn(vec![(layer.clone(), false), (layer, true)]);
        d.stitch_shapes[0][1] = vec![(0, 1)];
        for far in [false, true] {
            if far {
                // A short run far away forces a sparse grid and keeps the same peak.
                d.blocks[0].runs.push(crate::design::Run {
                    pts: vec![P::new(1e8, 1e8), P::new(1e8 + 1., 1e8)],
                    trim_before: true,
                });
            }
            let found = machine_issues(&d, &PlanOptions::default());
            let thick = found
                .iter()
                .find(|i| i.message.starts_with(SAID_THICK))
                .unwrap();
            assert_eq!(thick.shape, Some(1));
            assert_eq!(thick.at, Some(P::new(5.0, 5.0)));
            let mut opt = PlanOptions::default();
            opt.limits.thickest_thread = 12.0;
            let earlier = machine_issues(&d, &opt);
            let thick = earlier.iter().find(|i| i.message.starts_with(SAID_THICK)).unwrap();
            assert_eq!(thick.shape, Some(0));
        }
    }

    #[test]
    fn a_narrow_hole_has_its_own_location() {
        let s = shape(
            Geometry::Fill {
                rings: vec![rect(0.0, 0.0, 200.0, 200.0), rect(20.0, 30.0, 8.0, 40.0)],
                rule: FillRule::EvenOdd,
            },
            Kind::Fill,
        );
        let found = issues(&[s], None);
        let gap = found
            .iter()
            .find(|i| i.message.starts_with(SAID_GAP))
            .unwrap();
        assert_eq!(gap.at, Some(P::new(24.0, 50.0)));
    }

    /// A line of stitches `step` apart from `from` towards `to`.
    fn line(from: P, to: P, step: f64) -> Vec<P> {
        let n = (from.dist(to) / step).round().max(1.0) as usize;
        (0..=n)
            .map(|k| from.lerp(to, k as f64 / n as f64))
            .collect()
    }

    #[test]
    fn travel_shows_only_where_nothing_sewn_later_lies_over_it() {
        // A column's stitches (up and down across y 0 to 30, 0.2 mm
        // apart, from x = 0 to 60); then one long stitch of travel from
        // near its start out to x = 75; then a second column over
        // x 30 to 80, lying over the far half of the first.
        let column = |x0: f64, x1: f64| -> Vec<P> {
            let n = ((x1 - x0) / 2.0) as usize;
            (0..=n)
                .map(|k| P::new(x0 + k as f64 * 2.0, if k % 2 == 0 { 0.0 } else { 30.0 }))
                .collect()
        };
        let mut pts = column(0.0, 60.0);
        let from = pts.len();
        pts.extend([P::new(5.0, 15.0), P::new(75.0, 15.0)]);
        let to = pts.len() - 1;
        pts.extend(column(30.0, 80.0));
        let mut d = sewn(vec![(pts, false)]);
        d.travels = vec![crate::design::Travel {
            how: crate::design::TravelHow::Under,
            shape: 0,
            block: 0,
            run: 0,
            from,
            to,
        }];
        // It crosses 27 of the first column's stitches, but the second
        // column covers it from x = 27 on: what shows is the first two
        // millimetres, eleven stitches of it.
        let shows = exposed_travel(&d);
        assert_eq!(shows.len(), 1);
        assert!((9..=12).contains(&shows[0].rows), "{:?}", shows[0]);
        assert!(shows[0].mm < 3.5 && shows[0].at.x < 27.0, "{:?}", shows[0]);
        // With nothing sewn after it, all of it shows.
        d.blocks[0].runs[0].pts.truncate(to + 1);
        let shows = exposed_travel(&d);
        assert!(shows[0].rows >= 25 && shows[0].mm > 6.0, "{:?}", shows[0]);
    }

    #[test]
    fn rows_under_a_layer_sewn_since_dont_show() {
        // A square of fill 10 mm across: its underlay first, rows up and
        // down every 0.5 mm; then its top rows across, every 0.25 mm; then
        // travel on the slant over the middle of it, 5 mm each way (from
        // somewhere the last row didn't end: a stitch already there along
        // its line would be a row it lies along).
        let mut pts: Vec<P> = Vec::new();
        for k in 0..=20 {
            let x = k as f64 * 5.0;
            let (y0, y1) = if k % 2 == 0 {
                (0.0, 100.0)
            } else {
                (100.0, 0.0)
            };
            pts.extend([P::new(x, y0), P::new(x, y1)]);
        }
        for k in 0..=40 {
            let y = k as f64 * 2.5;
            let (x0, x1) = if k % 2 == 0 {
                (0.0, 100.0)
            } else {
                (100.0, 0.0)
            };
            pts.extend([P::new(x0, y), P::new(x1, y)]);
        }
        let from = pts.len();
        pts.extend([P::new(20.0, 30.0), P::new(70.0, 80.0)]);
        let to = pts.len() - 1;
        let mut d = sewn(vec![(pts, false)]);
        d.travels = vec![crate::design::Travel {
            how: crate::design::TravelHow::Under,
            shape: 0,
            block: 0,
            run: 0,
            from,
            to,
        }];
        // It crosses 20 of the top rows, and 10 rows of underlay under
        // them: only the top rows show.
        let shows = exposed_travel(&d);
        assert_eq!(shows.len(), 1);
        assert!((19..=21).contains(&shows[0].rows), "{:?}", shows[0]);
        // Rows up and down as close, with nothing over them: what it lies
        // on is those.
        let mut bare: Vec<P> = Vec::new();
        for k in 0..=40 {
            let x = k as f64 * 2.5;
            let (y0, y1) = if k % 2 == 0 {
                (0.0, 100.0)
            } else {
                (100.0, 0.0)
            };
            bare.extend([P::new(x, y0), P::new(x, y1)]);
        }
        let from = bare.len();
        bare.extend([P::new(20.0, 30.0), P::new(70.0, 80.0)]);
        let to = bare.len() - 1;
        let mut d = sewn(vec![(bare, false)]);
        d.travels = vec![crate::design::Travel {
            how: crate::design::TravelHow::Under,
            shape: 0,
            block: 0,
            run: 0,
            from,
            to,
        }];
        let shows = exposed_travel(&d);
        assert_eq!(shows.len(), 1);
        assert!((18..=21).contains(&shows[0].rows), "{:?}", shows[0]);
    }

    #[test]
    fn crowded_stitches_count_by_the_distance_they_take_up() {
        let every = |step: f64, n: usize| (0..n).map(|k| k as f64 * step).collect::<Vec<_>>();
        // Rows as far apart as rows are sewn count one each: a fill's at
        // 0.25 mm, a satin's stitches (0.4 mm, over and back), rows a
        // millimetre apart.
        assert_eq!(rows_worth(Vec::new()), 0);
        assert_eq!(rows_worth(every(2.5, 4)), 4);
        assert_eq!(rows_worth(every(2.0, 8)), 8);
        assert_eq!(rows_worth(every(10.0, 3)), 3);
        // (And a zigzag's crossed near its edge, where the stitch over
        // and the stitch back all but meet: as many as across its middle.)
        let near_edge: Vec<f64> = (0..8)
            .map(|k| (k / 2) as f64 * 4.0 + (k % 2) as f64 * 0.2)
            .collect();
        assert_eq!(rows_worth(near_edge), 8);
        // Ten stitches fanned into a corner, crossed within a tenth of a
        // millimetre, show no more than a couple of rows would.
        assert_eq!(rows_worth(every(0.1, 10)), 2);
        assert_eq!(rows_worth(every(0.25, 10)), 3);
        // Round the inside of a bend, twice as close as on a straight:
        // twelve stitches in 1.1 mm are worth the eight that 1.1 mm of
        // straight satin and one over would be.
        assert_eq!(rows_worth(every(1.0, 12)), 8);
        // Two such fans far apart are each their own: the plain cloth
        // between them isn't rows.
        let mut two = every(0.1, 10);
        two.extend(every(0.1, 10).iter().map(|d| d + 80.0));
        assert_eq!(rows_worth(two), 5);
    }

    #[test]
    fn a_stitch_range_is_short_contiguous_and_counts_hidden_travel_before_it() {
        let pts: Vec<_> = (0..9).map(|i| P::new(i as f64, 0.0)).collect();
        let mut design = sewn(vec![(pts.clone(), false)]);
        design.marks.push(crate::design::Mark {
            block: 0, run: 0, from: 1, to: 2, layer: crate::edited::Layer::Travel,
        });
        let mut place = Place { first: Some((0, 0, 2)), points: pts[2..7].to_vec(), ..Default::default() };
        assert_eq!(place.stitch_range(&design, 0, false), Some(3..=7));
        assert_eq!(place.stitch_range(&design, 0, true), Some(3..=7));
        place.points.push(pts[7]);
        assert_eq!(place.stitch_range(&design, 0, false), None);
        place.first = Some((0, 0, 0));
        place.points = pts[..3].to_vec();
        assert_eq!(place.stitch_range(&design, 0, false), None);
    }

    #[test]
    fn the_stitches_themselves_are_checked_for_what_a_machine_cant_sew() {
        let opt = PlanOptions {
            min_stitch: 6.0,
            ..Default::default()
        };
        let found = |d: &Design, what: &str| {
            let all = machine_issues(d, &opt);
            let hit: Vec<&Issue> = all.iter().filter(|i| i.message.contains(what)).collect();
            assert!(hit.len() <= 1, "{what}: said once an object: {all:?}");
            hit.first().map(|i| (i.shape, i.level, i.message.clone()))
        };
        let whats = [
            "too short: under",
            "too long: over",
            SAID_PIECES,
            SAID_HOLES,
            SAID_THICK,
            SAID_TINY,
        ];
        // A plain line of 2.5 mm stitches has nothing wrong with it.
        let good = sewn(vec![(
            line(P::new(0.0, 0.0), P::new(300.0, 0.0), 25.0),
            false,
        )]);
        assert_eq!(machine_issues(&good, &opt), []);
        // Two stitches under the document's 0.6 mm, in a line of good ones:
        // an error, for the object they're in, saying how many and where.
        let mut pts = line(P::new(0.0, 0.0), P::new(300.0, 0.0), 25.0);
        pts.insert(4, P::new(78.0, 0.0));
        pts.insert(9, P::new(204.0, 0.0));
        let short = sewn(vec![(pts, false)]);
        let (whose, level, text) = found(&short, whats[0]).expect("short stitches");
        // (And it keeps where the shortest is, for the canvas to show.)
        let spot = machine_issues(&short, &opt).into_iter().find(|i| i.message.contains(whats[0])).and_then(|i| i.at);
        assert_eq!(spot, Some(P::new(78.0, 0.0)));
        // Its places: each stitch too short, the shortest first, with its
        // two needle points; none for another object.
        let issue = machine_issues(&short, &opt).into_iter().find(|i| i.message.contains(whats[0])).unwrap();
        let at = places(&[], &short, &opt, [255; 3], &issue);
        assert_eq!(at.len(), 2);
        assert_eq!(at[0].lines, vec![vec![P::new(75.0, 0.0), P::new(78.0, 0.0)]]);
        assert_eq!(at[0].label, "0.30 mm stitch");
        assert_eq!(at[0].stitch_range(&short, 0, false), Some(4..=5));
        assert_eq!(at[1].stitch_range(&short, 0, false), Some(10..=11));
        assert_eq!(at[0].stitch_range(&short, 1, false), None);
        assert_eq!(at[1].lines, vec![vec![P::new(204.0, 0.0), P::new(200.0, 0.0)]]);
        let other = Issue { shape: Some(1), ..issue.clone() };
        assert!(places(&[], &short, &opt, [255; 3], &other).is_empty());
        assert_eq!((whose, level), (Some(0), Level::Error));
        assert!(
            text.starts_with("2 stitches") && text.contains("0.6 mm"),
            "{text}"
        );
        // One that's exactly the shortest is fine (as the plan leaves it).
        let exact = sewn(vec![(
            line(P::new(0.0, 0.0), P::new(60.0, 0.0), 6.0),
            false,
        )]);
        assert_eq!(found(&exact, whats[0]), None);
        // A stitch of 15 mm.
        let (_, level, text) = found(
            &sewn(vec![(
                vec![
                    P::new(0.0, 0.0),
                    P::new(30.0, 0.0),
                    P::new(180.0, 0.0),
                    P::new(210.0, 0.0),
                    P::new(240.0, 0.0),
                ],
                false,
            )]),
            whats[1],
        )
        .expect("a long stitch");
        assert_eq!(level, Level::Warning);
        assert!(
            text.starts_with("1 stitch ") && text.contains("15.0 mm"),
            "{text}"
        );
        // A piece of two stitches between cuts, after a long one.
        let short_piece = sewn(vec![
            (line(P::new(0.0, 0.0), P::new(300.0, 0.0), 25.0), false),
            (line(P::new(0.0, 100.0), P::new(50.0, 100.0), 25.0), true),
        ]);
        let (_, _, text) = found(&short_piece, whats[2]).expect("a short piece");
        assert!(text.starts_with("1 piece "), "{text}");
        // Its place is the piece itself: its stitches, and how short.
        let issue = machine_issues(&short_piece, &opt).into_iter().find(|i| i.message.contains(SAID_PIECES)).unwrap();
        let at = places(&[], &short_piece, &opt, [255; 3], &issue);
        assert_eq!(at.len(), 1);
        assert_eq!(at[0].lines, vec![line(P::new(0.0, 100.0), P::new(50.0, 100.0), 25.0)]);
        assert_eq!(at[0].label, "2 stitches, 5.0 mm between cuts");
        // (The same stitches without the cut are part of the long piece.)
        let joined = sewn(vec![
            (line(P::new(0.0, 0.0), P::new(300.0, 0.0), 25.0), false),
            (line(P::new(300.0, 30.0), P::new(350.0, 30.0), 25.0), false),
        ]);
        assert_eq!(found(&joined, whats[2]), None);
        // A fan of stitches that all come back to one point.
        let mut fan = Vec::new();
        for k in 0..9 {
            fan.push(P::new(100.5, 100.5));
            fan.push(P::new(60.0 + k as f64 * 12.0, 160.0));
        }
        let (_, _, text) = found(&sewn(vec![(fan, false)]), whats[3]).expect("a pile of holes");
        assert!(
            text.contains("in 1 spot:") && text.contains("up to 9"),
            "{text}"
        );
        // Six layers of rows 0.25 mm apart over the same square: 24 mm of
        // thread a square millimetre.
        let mut rows = Vec::new();
        for _layer in 0..6 {
            for k in 0..=40 {
                let y = k as f64 * 2.5;
                let (a, b) = (P::new(0.0, y), P::new(100.0, y));
                rows.extend(if k % 2 == 0 { [a, b] } else { [b, a] });
            }
        }
        let (_, level, text) = found(&sewn(vec![(rows.clone(), false)]), whats[4]).expect("thick");
        assert_eq!(level, Level::Info);
        assert!(text.contains("mm²"), "{text}");
        // Three layers of them (a border on a patch on a ground) aren't.
        let two: Vec<P> = rows[..rows.len() / 2].to_vec();
        assert_eq!(found(&sewn(vec![(two, false)]), whats[4]), None);
        // Thirty stitches a tenth and 0.4 of a millimetre long by turns (the
        // walk round a fill's edge that broke a customer's thread), among
        // stitches of 2.5 mm: one place, a warning.
        let mut walk = line(P::new(0.0, 0.0), P::new(100.0, 0.0), 25.0);
        let mut x = 100.0;
        for k in 0..30 {
            x += if k % 2 == 0 { 1.0 } else { 4.0 };
            walk.push(P::new(x, 0.0));
        }
        walk.extend(line(P::new(x + 25.0, 0.0), P::new(x + 125.0, 0.0), 25.0));
        let tiny_opt = PlanOptions::default();
        let all = machine_issues(&sewn(vec![(walk, false)]), &tiny_opt);
        let hit: Vec<&Issue> = all.iter().filter(|i| i.message.contains(whats[5])).collect();
        assert_eq!(hit.len(), 1, "{all:?}");
        assert_eq!(hit[0].level, Level::Warning);
        assert!(
            hit[0].message.contains("in 1 place:") && hit[0].message.contains("down to 0.25 mm"),
            "{}",
            hit[0].message
        );
        // A fill's rows 0.3 mm apart, each ending in a stitch that short,
        // aren't that: the stitches between are long.
        let mut rows = Vec::new();
        for k in 0..40 {
            let y = k as f64 * 3.0;
            let (a, b) = (P::new(0.0, y), P::new(30.0, y));
            rows.extend(if k % 2 == 0 { [a, b] } else { [b, a] });
        }
        assert_eq!(found(&sewn(vec![(rows, false)]), whats[5]), None);
        // And what the planner makes of ordinary shapes passes all six,
        // on a machine that wants stitches of 0.6 mm and more.
        let shapes = [
            shape(
                Geometry::Fill {
                    rings: vec![rect(0.0, 0.0, 300.0, 200.0)],
                    rule: FillRule::NonZero,
                },
                Kind::Fill,
            ),
            shape(
                Geometry::Stroke {
                    lines: vec![(vec![P::new(0.0, 260.0), P::new(300.0, 260.0)], false)],
                    width: 14.0,
                },
                Kind::Satin,
            ),
            shape(
                Geometry::Stroke {
                    lines: vec![(vec![P::new(0.0, 300.0), P::new(300.0, 320.0)], false)],
                    width: 3.0,
                },
                Kind::Run,
            ),
        ];
        let d = plan("t", &shapes, &opt);
        assert_eq!(machine_issues(&d, &opt), []);
    }

    #[test]
    fn an_object_that_sews_nothing_is_warned_of_whatever_its_stitch_type() {
        use crate::document::Document;
        let bar = |w: f64, h: f64| format!("M20 20h{w}v{h}h-{w}z");
        let (thin, small) = ("Too small to fill: ", "Couldn't work out this object's stitches (");
        for (id, d, says) in [
            // Nothing of their stitching fits in it, where Run would sew it.
            ("contour", bar(40.0, 0.4), format!("{thin}0.4 mm across")),
            ("ripple", bar(40.0, 0.6), format!("{thin}0.6 mm across")),
            ("meander", bar(1.0, 1.0), format!("{thin}1.0 mm across")),
            ("cross", bar(1.0, 1.0), format!("{thin}1.0 mm across")),
            ("fill", bar(40.0, 0.03), format!("{thin}0.03 mm across")),
            // A speck even Run has no stitch for, and a motif too big for
            // its shape.
            ("fill", bar(0.05, 0.05), format!("{small}0.05 × 0.05 mm)")),
            ("run", bar(0.05, 0.05), format!("{small}0.05 × 0.05 mm)")),
            ("motif_motif=0:0+40:0+40:40", bar(30.0, 30.0), format!("{small}30.0 × 30.0 mm)")),
        ] {
            let svg = format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="80mm" height="80mm" viewBox="0 0 80 80"><path id="{id}" fill="#c00" d="{d}"/></svg>"##
            );
            let mut doc = Document::from_svg(&svg, "t", None).unwrap();
            let opt = PlanOptions::default();
            let issues = |doc: &Document| {
                let design = crate::design::plan("t", &doc.shapes, &opt);
                (design.per_shape[0], check(&doc.shapes, &design, &opt, None, [255; 3]))
            };
            let (sewn, found) = issues(&doc);
            assert_eq!(sewn, 0, "{id}");
            let of_it: Vec<&Issue> =
                found.iter().filter(|i| i.shape == Some(0) && i.level == Level::Warning).collect();
            assert!(of_it.len() == 1 && of_it[0].message.starts_with(&says), "{id}: {of_it:?}");
            assert!(guide_for(of_it[0]).is_some(), "{id}");
            // What Fix Issues would do to it by itself leaves it sewn.
            if let Some(fix) = fix_for(of_it[0]) {
                assert_eq!(fix, Fix::Kind(Kind::Run), "{id}");
                doc.shapes[0].params.kind = Some(Kind::Run);
                assert!(issues(&doc).0 > 1, "{id}: sewn as Run");
            }
            // Nothing's said of one that isn't meant to sew.
            doc.shapes[0].params.kind = Some(Kind::Skip);
            assert!(issues(&doc).1.iter().all(|i| i.shape.is_none()), "{id}");
        }
    }

    #[test]
    fn reports_fully_covered_objects() {
        let under = shape(
            Geometry::Fill {
                rings: vec![rect(10.0, 10.0, 50.0, 50.0)],
                rule: FillRule::NonZero,
            },
            Kind::Fill,
        );
        let over = shape(
            Geometry::Fill {
                rings: vec![rect(0.0, 0.0, 100.0, 100.0)],
                rule: FillRule::NonZero,
            },
            Kind::Fill,
        );
        let i = issues(&[under.clone(), over.clone()], None);
        assert!(
            i.iter()
                .any(|x| x.shape == Some(0) && x.message.contains("Covered by objects on top")),
            "{i:?}"
        );
        // Under a fill that fades it shows through: still sewn, nothing said.
        let mut shading = over;
        shading.params.fade = Some(80.0);
        let i = issues(&[under, shading], None);
        assert!(i.is_empty(), "{i:?}");
    }

    #[test]
    fn machine_issues_handles_outlier_stitch_without_oom() {
        let d = sewn(vec![(
            vec![
                P::new(0.0, 0.0),
                P::new(20.0, 0.0),
                P::new(1e6, 1e6),
                P::new(1e6 + 20.0, 1e6),
            ],
            false,
        )]);
        let issues = machine_issues(&d, &PlanOptions::default());
        assert!(
            issues
                .iter()
                .any(|i| i.message.contains("too long: over")),
            "{issues:?}"
        );
    }

    /// Your own designs' travel, judged by [`travel_seen`]: a line of
    /// figures for each `.svg` in the folder `ZIGZAG_DESIGNS`, and the
    /// whole. `ZIGZAG_CONNECT` sets the document's Connect and Blend
    /// first (`off`, or `connect=3,blend=12`; as saved without it), and
    /// `ZIGZAG_TRAVEL_SHEETS` names a folder for a picture of each: its
    /// stitches as thread, in the order sewn, with its travel drawn over
    /// them (hidden: green dashes; in sight on its own color: blue dots;
    /// in sight: yellow to red by how much it shows; cuts: red dashes),
    /// the travel that shows numbered (a hand-drawn way as R).
    /// (`cargo test --profile trial --lib -- --ignored travel_in_designs_of_your_own --nocapture`)
    #[test]
    #[ignore]
    fn travel_in_designs_of_your_own() {
        use crate::document::Document;
        let dir = std::env::var("ZIGZAG_DESIGNS").expect("ZIGZAG_DESIGNS: a folder of .svg files");
        let connect = std::env::var("ZIGZAG_CONNECT").unwrap_or_default();
        let sheets = std::env::var("ZIGZAG_TRAVEL_SHEETS").ok();
        let mut paths: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|e| e == "svg"))
            .collect();
        paths.sort();
        assert!(!paths.is_empty(), "no .svg files in {dir}");
        // (The planner's travel; the ways drawn by hand are the person's,
        // and counted apart: drawn_seen_mm, drawn_shown.)
        println!(
            "design\ttrims\ttravels\ttravel_mm\thidden_mm\ton_top_mm\talong_mm\tcloth_mm\tseen_mm\tshown\tdrawn_seen_mm\tdrawn_shown"
        );
        let mut total = [0.0f64; 11];
        for path in &paths {
            let name = path.file_stem().unwrap().to_string_lossy().into_owned();
            let Ok(mut doc) = Document::open(path) else {
                println!("{name}\t(couldn't be read)");
                continue;
            };
            for tok in connect.split(',').filter(|t| !t.is_empty()) {
                match tok.split_once('=') {
                    _ if tok == "off" => {
                        doc.settings.connect_mm = 0.0;
                        doc.settings.blend_mm = 0.0;
                    }
                    Some(("connect", v)) => doc.settings.connect_mm = v.parse().unwrap(),
                    Some(("blend", v)) => doc.settings.blend_mm = v.parse().unwrap(),
                    _ => panic!("ZIGZAG_CONNECT: `{tok}` isn't off, connect=MM or blend=MM"),
                }
            }
            let d = doc.plan();
            let all = travel_seen(&d, doc.settings.cloth);
            let drawn = |t: &&TravelSeen| t.how == crate::design::TravelHow::Routed;
            let seen: Vec<TravelSeen> = all.iter().filter(|t| !drawn(t)).cloned().collect();
            let sum = |f: fn(&TravelSeen) -> f64| seen.iter().map(f).sum::<f64>();
            let shown = seen.iter().filter(|t| t.seen_mm >= TRAVEL_SEEN_MM).count();
            let drawn_seen: f64 = all.iter().filter(drawn).map(|t| t.seen_mm).sum();
            let drawn_shown = all.iter().filter(drawn).filter(|t| t.seen_mm >= TRAVEL_SEEN_MM).count();
            let row = [
                d.trim_count() as f64,
                seen.len() as f64,
                sum(|t| t.mm),
                sum(|t| t.hidden_mm),
                sum(|t| t.across_mm + t.along_mm),
                sum(|t| t.along_mm),
                sum(|t| t.cloth_mm),
                sum(|t| t.seen_mm),
                shown as f64,
                drawn_seen,
                drawn_shown as f64,
            ];
            for (t, v) in total.iter_mut().zip(row) {
                *t += v;
            }
            if std::env::var("ZIGZAG_TRAVEL_LIST").is_ok() {
                for t in all.iter().filter(|t| t.seen_mm >= TRAVEL_SEEN_MM) {
                    let s = &doc.shapes[t.shape];
                    eprintln!(
                        "  {name} shape {} {:?} {:?} via={:?} join={:?}: {:.1} mm, cloth {:.1}, on top {:.1}, shows {:.1}",
                        t.shape, s.label, t.how, s.params.via.is_some(), s.params.join,
                        t.mm, t.cloth_mm, t.across_mm + t.along_mm, t.seen_mm
                    );
                }
            }
            println!(
                "{name}\t{}\t{}\t{:.1}\t{:.1}\t{:.1}\t{:.1}\t{:.1}\t{:.1}\t{}\t{:.1}\t{}",
                row[0], row[1], row[2], row[3], row[4], row[5], row[6], row[7], row[8], row[9], row[10]
            );
            if let Some(out) = &sheets {
                std::fs::create_dir_all(out).unwrap();
                let svg = travel_sheet(&name, &d, doc.settings.cloth, &all);
                std::fs::write(format!("{out}/{name}.svg"), svg).unwrap();
                // What's numbered on it, a line each, with room for a
                // verdict by eye (`shows` or `fine`) in the last column.
                use std::io::Write;
                let list = format!("{out}/judged.tsv");
                let new = !std::path::Path::new(&list).exists();
                let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&list).unwrap();
                if new {
                    writeln!(f, "design\ttravel\thow\tmm\tseen_mm\tcloth_mm\ton_top_mm\tverdict").unwrap();
                }
                let mut k = 0;
                for t in all.iter().filter(|t| t.seen_mm >= TRAVEL_SEEN_MM) {
                    k += 1;
                    let tag = if t.how == crate::design::TravelHow::Routed { "R" } else { "T" };
                    writeln!(
                        f,
                        "{name}\t{tag}{k}\t{:?}\t{:.1}\t{:.1}\t{:.1}\t{:.1}\t",
                        t.how, t.mm, t.seen_mm, t.cloth_mm, t.across_mm + t.along_mm
                    )
                    .unwrap();
                }
            }
        }
        println!(
            "all\t{}\t{}\t{:.1}\t{:.1}\t{:.1}\t{:.1}\t{:.1}\t{:.1}\t{}\t{:.1}\t{}",
            total[0], total[1], total[2], total[3], total[4], total[5], total[6], total[7], total[8], total[9], total[10]
        );
    }

    /// A picture of a design's travel, for judging by eye what
    /// [`travel_seen`] finds (see `travel_in_designs_of_your_own`).
    fn travel_sheet(name: &str, d: &Design, cloth: [u8; 3], seen: &[TravelSeen]) -> String {
        use std::fmt::Write;
        let mut b = Bounds::empty();
        d.blocks.iter().flat_map(|k| &k.runs).flat_map(|r| &r.pts).for_each(|&q| b.add(q));
        let (pad, head) = (40.0, 70.0);
        let (x0, y0) = (b.min.x - pad, b.min.y - pad - head);
        let (w, h) = (b.width() + 2.0 * pad, b.height() + 2.0 * pad + head);
        let rgb = |c: [u8; 3]| format!("rgb({},{},{})", c[0], c[1], c[2]);
        let dark = |c: [u8; 3]| c.map(|v| (v as f64 * 0.55) as u8);
        let line = |s: &mut String, pts: &[P], stroke: &str, width: f64, extra: &str| {
            let p: Vec<String> = pts.iter().map(|q| format!("{:.1},{:.1}", q.x, q.y)).collect();
            let _ = write!(
                s,
                r#"<polyline points="{}" fill="none" stroke="{stroke}" stroke-width="{width}" stroke-linejoin="round" stroke-linecap="round" {extra}/>"#,
                p.join(" ")
            );
        };
        let mut s = String::new();
        let _ = write!(
            s,
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="{x0:.1} {y0:.1} {w:.1} {h:.1}" width="{:.0}" height="{:.0}"><rect x="{x0:.1}" y="{y0:.1}" width="{w:.1}" height="{h:.1}" fill="{}"/>"#,
            w * 1.5,
            h * 1.5,
            rgb(cloth)
        );
        // The stitches as thread, in the order sewn: an edge, then the thread.
        let mut cuts = Vec::new();
        for k in &d.blocks {
            for (i, r) in k.runs.iter().enumerate() {
                line(&mut s, &r.pts, &rgb(dark(k.color)), 4.2, "");
                line(&mut s, &r.pts, &rgb(k.color), 3.0, "");
                if i > 0
                    && r.trim_before
                    && let (Some(&p), Some(&q)) = (k.runs[i - 1].pts.last(), r.pts.first())
                {
                    cuts.push([p, q]);
                }
            }
        }
        for c in &cuts {
            line(&mut s, c, "#d00000", 3.0, r#"stroke-dasharray="10 7" opacity="0.8""#);
        }
        let mut shown = 0;
        for t in seen {
            for &(a, b, v) in &t.pieces {
                if v < 0.0 {
                    line(&mut s, &[a, b], "#00b050", 2.0, r#"stroke-dasharray="4 4""#);
                } else if v < 0.05 {
                    // (In sight, but on its own color: blue dots.)
                    line(&mut s, &[a, b], "#1060ff", 2.5, r#"stroke-dasharray="2 4""#);
                } else {
                    // Yellow (barely) to red (plain as can be).
                    let g = (220.0 * (1.0 - v)) as u8;
                    line(&mut s, &[a, b], "black", 7.0, r#"opacity="0.6""#);
                    line(&mut s, &[a, b], &format!("rgb(255,{g},0)"), 4.5, "");
                }
            }
            if t.seen_mm >= TRAVEL_SEEN_MM {
                shown += 1;
                let tag = if t.how == crate::design::TravelHow::Routed { "R" } else { "T" };
                let at = t
                    .pieces
                    .iter()
                    .find(|p| p.2 >= 0.0)
                    .map_or(P::default(), |p| p.0.lerp(p.1, 0.5));
                let _ = write!(
                    s,
                    r#"<text x="{:.1}" y="{:.1}" font-family="Helvetica" font-size="22" font-weight="bold" fill="white" stroke="black" stroke-width="5" paint-order="stroke">{tag}{}</text>"#,
                    at.x + 6.0,
                    at.y - 6.0,
                    shown
                );
            }
        }
        let total = |f: fn(&TravelSeen) -> f64| seen.iter().map(f).sum::<f64>();
        let _ = write!(
            s,
            r#"<rect x="{x0:.1}" y="{y0:.1}" width="{w:.1}" height="{head}" fill="white"/><text x="{:.1}" y="{:.1}" font-family="Helvetica" font-size="18" fill="black">{name}: {} cuts · travel {:.0} mm, {:.0} hidden · shows {:.1} mm · {shown} in sight</text></svg>"#,
            x0 + 12.0,
            y0 + 42.0,
            d.trim_count(),
            total(|t| t.mm),
            total(|t| t.hidden_mm),
            total(|t| t.seen_mm),
        );
        s
    }

    /// A way drawn by hand that stands out is named on the object it's
    /// drawn to, with how much of it shows; one that doesn't, isn't.
    #[test]
    fn a_drawn_route_that_shows_is_named() {
        let red = |r: Polyline, via: Option<Vec<crate::params::LinePoint>>| {
            let mut s = shape(Geometry::Fill { rings: vec![r], rule: FillRule::NonZero }, Kind::Fill);
            s.color = [200, 0, 0];
            s.params.via = via;
            s
        };
        // Round below the gap between them, over the cloth.
        let via = vec![
            crate::params::LinePoint::corner(2.0, 10.0),
            crate::params::LinePoint::corner(12.0, 10.0),
        ];
        let two = [red(rect(0.0, 0.0, 40.0, 40.0), None), red(rect(100.0, 0.0, 40.0, 40.0), Some(via))];
        let opt = crate::design::PlanOptions::default();
        let d = plan("t", &two, &opt);
        assert_eq!(d.trim_count(), 0);
        assert_eq!(d.routes.len(), 1);
        let said = |cloth: [u8; 3]| {
            check(&two, &d, &opt, None, cloth)
                .into_iter()
                .filter(|i| i.message.starts_with("Drawn thread route shows"))
                .collect::<Vec<_>>()
        };
        let white = said([255, 255, 255]);
        assert_eq!(white.len(), 1, "{white:?}");
        assert_eq!(white[0].shape, Some(1));
        assert!(white[0].message.contains("on bare cloth"), "{}", white[0].message);
        let seen = route_seen(&d, [255, 255, 255]);
        assert_eq!(seen.len(), 1);
        assert!(seen[0].seen_mm >= 5.0 && seen[0].cloth_mm >= 5.0, "{seen:?}");
        // On red cloth, red thread: nothing to say.
        assert!(said([200, 0, 0]).is_empty());
        // And nothing measured where nothing's drawn.
        let plain = plan("t", &[two[0].clone(), red(rect(100.0, 0.0, 40.0, 40.0), None)], &opt);
        assert!(route_seen(&plain, [255, 255, 255]).is_empty());
    }

    /// Travel is judged as sewn: across contrasting cloth it all shows,
    /// across cloth of its own color none of it does, and under a fill
    /// sewn after it, it's hidden.
    #[test]
    fn travel_shows_by_what_it_lies_on() {
        let red = |r: Polyline| {
            let mut s = shape(Geometry::Fill { rings: vec![r], rule: FillRule::NonZero }, Kind::Fill);
            s.color = [200, 0, 0];
            s
        };
        let two = vec![red(rect(0.0, 0.0, 40.0, 40.0)), red(rect(100.0, 0.0, 40.0, 40.0))];
        let judged = |shapes: &[Shape], cloth: [u8; 3]| {
            let opt = crate::design::PlanOptions {
                connect: 150.0,
                cloth,
                ..crate::design::PlanOptions::default()
            };
            let d = plan("t", shapes, &opt);
            assert_eq!(d.trim_count(), 0, "sewn across");
            travel_seen(&d, cloth)
        };
        let sum = |seen: &[TravelSeen], f: fn(&TravelSeen) -> f64| seen.iter().map(f).sum::<f64>();
        // On white cloth: the gap in plain sight (6 mm between the
        // squares, less a thread's width at each edge it touches).
        let white = judged(&two, [255, 255, 255]);
        assert!(sum(&white, |t| t.cloth_mm) >= 4.0, "{white:?}");
        assert!(sum(&white, |t| t.seen_mm) >= 3.5, "{white:?}");
        assert!(white.iter().any(|t| t.seen_mm >= TRAVEL_SEEN_MM));
        // On red cloth, red thread: there, but not to be seen.
        let on_red = judged(&two, [200, 0, 0]);
        assert!(sum(&on_red, |t| t.cloth_mm) >= 4.0, "{on_red:?}");
        assert!(sum(&on_red, |t| t.seen_mm) < 0.2, "{on_red:?}");
        // Under a black bar sewn over the gap afterwards: hidden.
        let mut over = shape(
            Geometry::Fill { rings: vec![rect(30.0, -10.0, 80.0, 60.0)], rule: FillRule::NonZero },
            Kind::Fill,
        );
        over.color = [0, 0, 0];
        let mut three = two.clone();
        three.push(over);
        let under = judged(&three, [255, 255, 255]);
        let under: Vec<_> = under.into_iter().filter(|t| t.shape == 1).collect();
        let travel = sum(&under, |t| t.mm);
        assert!(travel >= 5.0, "{under:?}");
        // (What isn't under the bar lies on the square's own stitches.)
        assert_eq!(sum(&under, |t| t.cloth_mm), 0.0, "{under:?}");
        assert!(sum(&under, |t| t.hidden_mm) >= 0.6 * travel, "{under:?}");
        assert!(sum(&under, |t| t.seen_mm) < 0.3, "{under:?}");
    }

    /// Thick squares side by side are one place wherever the design lies:
    /// across an axis too, with the squares' corners half a square off
    /// zero (rounded apart, the two used to be two places).
    #[test]
    fn thick_squares_either_side_of_an_axis_are_one_place() {
        let square = |x: f64, y: f64| Place {
            squares: vec![Bounds { min: P::new(x, y), max: P::new(x + DENSE_CELL, y + DENSE_CELL) }],
            how: 1.0,
            ..Default::default()
        };
        let half = DENSE_CELL / 2.0;
        let across_x = join_squares(vec![square(-half, 30.0), square(half, 30.0)]);
        assert_eq!(across_x.len(), 1, "{across_x:?}");
        let across_y = join_squares(vec![square(30.0, -half), square(30.0, half)]);
        assert_eq!(across_y.len(), 1, "{across_y:?}");
        let apart = join_squares(vec![square(-half, 30.0), square(half + DENSE_CELL, 30.0)]);
        assert_eq!(apart.len(), 2, "{apart:?}");
    }
}

//! What agents can do with the live document (MCP tools): the tools
//! themselves, over the editor and the workspace, and how a call runs
//! ([`run_tool`]: argument checks, planning when a tool reads the
//! stitches, batches as one undo step, a panic answered as an error, the
//! short `terse` answer).
//!
//! A document tool is a method here (`impl Workspace { fn tool_x(&mut
//! self, ed: &mut Editor, args: &Value) -> Result<ToolResult, String> }`)
//! and an arm of [`Workspace::document_tool`]. A tool only the window can
//! carry out (tabs, files, the machine, teaching, the person's notes and
//! choices) is the window's: its [`Agent::window_tool`]. The window lists
//! every tool it serves ([`Agent::tool_specs`]: the studio's catalogue is
//! `tools::tool_specs`).

use serde_json::Value;
use crate::checks::{Issue, Level};
use crate::document::{Document, INCOMPLETE_FILE, Placement};
use crate::editor::Editor;
use crate::editor::machines::{HOOPS, SPM};
use crate::editor::objects::{allowed_kinds, kind_name, shape_bounds};
use crate::editor::workspace::Workspace;
use crate::formats::preview::{Art, PreviewOptions, render_png};
use crate::geom::{Bounds, P};
use crate::params::{FABRICS, Kind, Params, fill_underlay, parse_hex, underlay};
use crate::svg::{Geometry, Part};
use serde_json::json;
use std::path::PathBuf;

/// One piece of a tool's answer.
#[derive(Clone, Debug)]
pub enum Content {
    Text(String),
    Image(Vec<u8>),
}

/// A tool's answer.
#[derive(Clone, Debug)]
pub struct ToolResult {
    pub content: Vec<Content>,
    pub is_error: bool,
}

impl ToolResult {
    pub fn text(s: impl Into<String>) -> Self {
        ToolResult {
            content: vec![Content::Text(s.into())],
            is_error: false,
        }
    }
    pub fn json(v: &Value) -> Self {
        // (Compact: an agent reads every byte of it.)
        Self::text(v.to_string())
    }
    pub fn error(s: impl Into<String>) -> Self {
        ToolResult {
            content: vec![Content::Text(s.into())],
            is_error: true,
        }
    }
}


/// The thread a setting may add on a color not its own (mm, a line that
/// shows) and not count as showing: about none, less the drawing's own
/// rounding. (Thread on its own color is texture, said but allowed.)
pub const SHOWS_MM: f64 = 1.0;
/// How wide the stitches are drawn to see where a setting's thread lies.
pub const LOOK_PX: u32 = 1200;
/// Range for preview display only. Keep analysis independent of user preferences.
pub const PREVIEW_THREAD_MIN_MM: f64 = 0.05;
pub const PREVIEW_THREAD_MAX_MM: f64 = 2.0;
pub const PREVIEW_THREAD_DEFAULT_MM: f64 = 0.40;

/// Reference width for comparing stitch plans, mm.
pub const THREAD_MM: f64 = 0.38;

/// The thread charts' ids, as tools take them (with "none" first, for one
/// that may be left off).
pub fn thread_chart_ids(none: bool) -> Vec<&'static str> {
    none.then_some("none")
        .into_iter()
        .chain(crate::editor::threads::Brand::all().into_iter().map(|b| b.id()))
        .collect()
}

/// How many pixels change color clearly between two drawings of the same
/// frame (premultiplied RGBA): thread that lies on another color.
pub fn changed_px(now: &(u32, u32, Vec<u8>), then: &(u32, u32, Vec<u8>)) -> usize {
    if (now.0, now.1) != (then.0, then.1) {
        return usize::MAX / 2;
    }
    now.2
        .chunks_exact(4)
        .zip(then.2.chunks_exact(4))
        .filter(|(a, b)| (0..3).any(|k| (a[k] as i32 - b[k] as i32).abs() > 40))
        .count()
}



/// The direction a filled shape's outline runs along most (its principal
/// axis, from the outline's segments weighted by length), as a fill angle
/// (degrees, y down), and how much longer it is that way than across.
pub fn principal_axis(rings: &[crate::geom::Polyline]) -> Option<(f64, f64)> {
    let segs = || {
        rings.iter().flat_map(|r| {
            (0..r.len()).map(move |k| {
                let (a, b) = (r[k], r[(k + 1) % r.len()]);
                ((a.x + b.x) / 2.0, (a.y + b.y) / 2.0, a.dist(b))
            })
        })
    };
    let total: f64 = segs().map(|s| s.2).sum();
    if total <= 0.0 {
        return None;
    }
    let (mx, my) = segs().fold((0.0, 0.0), |(x, y), s| (x + s.0 * s.2, y + s.1 * s.2));
    let (mx, my) = (mx / total, my / total);
    let (mut xx, mut yy, mut xy) = (0.0, 0.0, 0.0);
    for (x, y, l) in segs() {
        xx += l * (x - mx) * (x - mx);
        yy += l * (y - my) * (y - my);
        xy += l * (x - mx) * (y - my);
    }
    let half = (xx + yy) / 2.0;
    let r = (((xx - yy) / 2.0).powi(2) + xy * xy).sqrt();
    let (big, small) = (half + r, (half - r).max(1e-9));
    let angle = 0.5 * (2.0 * xy).atan2(xx - yy);
    Some((
        crate::editor::objects::normalize_angle(angle.to_degrees()),
        (big / small).sqrt(),
    ))
}

/// A batch step failed for want of an object (`why`, its error) that was
/// there when the batch began: which earlier step took it away, to say so.
/// `names_before[j]`: the objects before step j (the failed one last).
pub fn gone_in_batch(why: &str, names_before: &[Vec<String>], steps: &[Value]) -> Option<String> {
    let name = why.strip_prefix("no object named '")?.split("'.").next()?;
    let first = names_before.first()?;
    if !first.iter().any(|n| n == name) {
        return None;
    }
    let j = (0..names_before.len() - 1).find(|&j| {
        names_before[j].iter().any(|n| n == name) && !names_before[j + 1].iter().any(|n| n == name)
    })?;
    let tool = steps
        .get(j)?
        .get("tool")
        .and_then(Value::as_str)
        .unwrap_or("?");
    let how = match tool {
        "delete_object" => " (deleting a shape takes its outline with it)",
        "trace_image" | "simplify_design" | "clean_up" | "break_into_columns"
        | "break_apart_applique" | "create_outlines" => " (it replaces objects with new ones)",
        _ => "",
    };
    Some(format!(
        "'{name}' was there when the batch began: step {j} ({tool}) took it away{how}."
    ))
}

/// The error for an object name that isn't there. It names a dozen of the
/// objects, not all of them: a traced design has hundreds, and the whole list
/// filled the chat. `get_design` has the rest.
pub fn no_object_named(asked: &str, names: &[String]) -> String {
    const SHOWN: usize = 12;
    let some = names
        .iter()
        .take(SHOWN)
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(", ");
    match names.len() {
        0 => format!("no object named '{asked}': the design has no objects"),
        n if n <= SHOWN => format!("no object named '{asked}'. Objects: {some}"),
        n => format!(
            "no object named '{asked}'. Objects: {some}, and {} more (get_design lists them all)",
            n - SHOWN
        ),
    }
}

pub fn obj_schema() -> Value {
    json!({ "description": "Object: its index in sewing order (0-based), its name from get_design, or the id you gave it in an SVG (Face_mask for \"Face mask\").", "oneOf": [{ "type": "integer" }, { "type": "string" }] })
}

pub fn text_props(new: bool) -> Value {
    let mut p = json!({
        "text": { "type": "string" },
        "font": { "type": "string", "description": "Font family (see list_fonts). Default: a clean sans." },
        "size_mm": { "type": "number", "description": "Capital letter height, 2 to 80. Default 8." },
        "spacing_mm": { "type": "number", "description": "Extra letter spacing. Default 0.4." },
        "arc_mm": { "type": "number", "description": "Arc radius: 0 straight, >0 over the top, <0 along the bottom." },
        "bold": { "type": "boolean", "description": "Default true: bold letters make better satin columns." },
        "italic": { "type": "boolean" },
        "color": { "type": "string", "description": "#rrggbb" },
        "kind": { "type": "string", "enum": ["satin", "fill", "run"], "description": "Default satin." },
        "leading": { "type": "number", "description": "Line spacing for multi-line text (newlines in `text`), as a multiple of the letter height. Default 1.5." },
        "align": { "type": "string", "enum": ["left", "center", "right"], "description": "Line alignment. Default center." },
        "h_scale": { "type": "number", "description": "Horizontal scale, percent (20 to 400). Default 100." },
        "v_scale": { "type": "number", "description": "Vertical scale, percent. Default 100." },
        "case": { "type": "string", "enum": ["as", "upper", "lower", "title"], "description": "Letter case applied to the text. Default as typed." },
        "on_path": { "description": "Put the text on an existing path object's outline (the object is then not sewn, and stays that way until its kind is set again); null takes it off.", "oneOf": [{ "type": "integer" }, { "type": "string" }, { "type": "null" }] },
        "path_offset": { "type": "number", "description": "On a path: where the text starts, 0–1 along it." },
        "path_end": { "type": ["number", "null"], "description": "On a path: where the text's room ends, 0–1 along it. The text is aligned between path_offset and this, and letters that don't fit aren't sewn. Round a closed path it can be before path_offset (it goes on over the path's start), and the same as it is all the way round. null: none set." },
        "path_flip": { "type": "boolean", "description": "On a path: letters on the other side." },
        "link": { "type": "string", "enum": ["off", "jump", "run"], "description": "Link Letters: letters no further apart than link_mm are sewn on from one to the next without a cut, by a jump (a loose thread to snip by hand) or a run (running stitches, which show), each letter finished beside the next. A letter set to cut or not in the Sequence panel is as it's set. Default off." },
        "link_mm": { "type": "number", "description": "Link Letters: how far apart letters may be and still be joined, 0.5 to 20 mm. Default 3." },
        "kern": { "type": "array", "description": "Pair kerning: for each, the 0-based character index and how far (mm) to move it and the rest of the line; replaces any kerning set before.", "items": { "type": "object", "properties": { "at": { "type": "integer" }, "mm": { "type": "number" } }, "required": ["at", "mm"] } }
    });
    if new {
        p["x_mm"] = json!({ "type": "number", "description": "Center x (mm from hoop center). Default 0." });
        p["y_mm"] = json!({ "type": "number", "description": "Center y. Default 0." });
    } else {
        p["object"] = obj_schema();
    }
    p
}

/// The least and most spacing, mm, an object's stitches may be set to. (The
/// open stitches are spaced wider than rows of fill: as far as their panels
/// go.)
fn spacing_range(p: &crate::params::Params) -> (f64, f64) {
    use crate::params::defaults;
    let of = |r: std::ops::RangeInclusive<f64>| (*r.start(), *r.end());
    match p.kind {
        Some(Kind::Meander) => (0.1, 8.0),
        Some(Kind::Blanket | Kind::Ripple) => (0.1, 6.0),
        Some(Kind::Contour) => (0.1, *defaults::CONTOUR_SPACING_MM.end()),
        Some(Kind::Couching) => of(defaults::COUCHING_SPACING_MM),
        Some(Kind::Photo) => of(crate::photo::SPACING_MM),
        Some(Kind::Applique) if !p.applique_cover().tacks() => {
            of(defaults::APPLIQUE_PRONG_SPACING_MM)
        }
        _ => (0.1, 2.0),
    }
}

/// Apply text tool arguments onto a spec.
pub fn apply_text_args(spec: &mut crate::document::TextSpec, args: &Value) -> Result<(), String> {
    if let Some(v) = args.get("text") {
        spec.retype(v.as_str().ok_or("text must be a string")?);
    }
    let font_changed = args.get("font").is_some();
    if let Some(v) = args.get("font") {
        let want = v.as_str().ok_or("font must be a string")?;
        let fonts = crate::document::font_families();
        spec.font = fonts
            .iter()
            .find(|f| f.eq_ignore_ascii_case(want))
            .cloned()
            .ok_or_else(|| format!("font '{want}' isn't installed; call list_fonts"))?;
        spec.like = None;
    }
    let bx_font = crate::formats::bx::font(&spec.font);
    if font_changed
        && let Some(ref f) = bx_font
    {
        if args.get("size_mm").is_none() {
            spec.size_mm = (f.cap * crate::formats::bx::UNIT_MM * 10.0).round() / 10.0;
        }
        if args.get("spacing_mm").is_none() {
            spec.spacing_mm = 0.0;
        }
    }
    // (A number that isn't one, or a yes that isn't true or false, is
    // said so: left out, the text would come back unchanged and look done.)
    let num = |k: &str| -> Result<Option<f64>, String> {
        match args.get(k) {
            None => Ok(None),
            Some(v) => v
                .as_f64()
                .filter(|v| v.is_finite())
                .map(Some)
                .ok_or(format!("`{k}` must be a number")),
        }
    };
    let flag = |k: &str| -> Result<Option<bool>, String> {
        match args.get(k) {
            None => Ok(None),
            Some(v) => v
                .as_bool()
                .map(Some)
                .ok_or(format!("`{k}` must be true or false")),
        }
    };
    if let Some(v) = num("size_mm")? {
        let max_size = if bx_font.is_some() { 200.0 } else { 80.0 };
        spec.size_mm = v.clamp(2.0, max_size);
    }
    let link_mm = num("link_mm")?.map(|v| v.clamp(0.5, crate::params::Link::LINK_MAX));
    if let Some(v) = args.get("link") {
        use crate::params::Link;
        let how = match v.as_str() {
            Some("off") => None,
            Some("jump") => Some(Link::Jump),
            Some("run") => Some(Link::Run),
            _ => return Err("link must be off, jump or run".into()),
        };
        let mm = link_mm.or(spec.link.map(|l| l.1)).unwrap_or(3.0);
        spec.link = how.map(|h| (h, mm));
    } else if let Some(mm) = link_mm {
        let Some(link) = spec.link.as_mut() else {
            return Err("`link_mm` requires `link` to be \"jump\" or \"run\"".into());
        };
        link.1 = mm;
    }
    if let Some(v) = num("spacing_mm")? {
        spec.spacing_mm = v.clamp(-2.0, 10.0);
    }
    if let Some(v) = num("arc_mm")? {
        spec.arc_mm = if v.abs() < 0.5 {
            0.0
        } else {
            v.signum() * v.abs().clamp(5.0, 200.0)
        };
    }
    if let Some(v) = flag("bold")? {
        spec.bold = v;
    }
    if let Some(v) = flag("italic")? {
        spec.italic = v;
    }
    if let Some(v) = args.get("color") {
        spec.color = v
            .as_str()
            .and_then(parse_hex)
            .ok_or("color must look like #rrggbb")?;
    }
    if let Some(v) = args.get("kind") {
        spec.kind = match v.as_str() {
            Some("satin") => Kind::Satin,
            Some("fill") => Kind::Fill,
            Some("run") => Kind::Run,
            _ => return Err("kind must be satin, fill or run".into()),
        };
    }
    if let Some(v) = num("leading")? {
        spec.leading = v.clamp(0.5, 5.0);
    }
    if let Some(v) = args.get("align") {
        spec.align = v
            .as_str()
            .and_then(crate::document::Align::parse)
            .ok_or("align must be left, center or right")?;
    }
    if let Some(v) = num("h_scale")? {
        spec.h_scale = v.clamp(20.0, 400.0);
    }
    if let Some(v) = num("v_scale")? {
        spec.v_scale = v.clamp(20.0, 400.0);
    }
    if let Some(v) = args.get("case") {
        spec.case = v
            .as_str()
            .and_then(crate::document::Case::parse)
            .ok_or("case must be as, upper, lower or title")?;
    }
    if let Some(v) = num("path_offset")? {
        spec.path_offset = v.clamp(0.0, 1.0);
    }
    if args.get("path_end").is_some_and(Value::is_null) {
        spec.path_end = None;
    } else if let Some(v) = num("path_end")? {
        spec.path_end = Some(v.clamp(0.0, 1.0));
    }
    if let Some(v) = flag("path_flip")? {
        spec.path_flip = v;
    }
    if let Some(list) = args.get("kern") {
        let list = list.as_array().ok_or("kern must be a list of {at, mm}")?;
        spec.kern.clear();
        for item in list {
            let at = item
                .get("at")
                .and_then(Value::as_u64)
                .ok_or("kern.at must be an index")? as usize;
            let mm = item
                .get("mm")
                .and_then(Value::as_f64)
                .ok_or("kern.mm must be a number")?;
            spec.set_kern(at, mm.clamp(-5.0, 5.0));
        }
    }
    Ok(())
}







/// Tools that only look: they change nothing, and their results are what
/// was asked for.
/// A tool that reads the stitches (so they're planned before it runs).
pub fn reads_stitches(name: &str) -> bool {
    matches!(
        name,
        "get_design"
            | "get_cuts"
            | "render_preview"
            | "check_design"
            | "review_design"
            | "fix_issues"
            | "export"
            | "send_to_skitch"
            | "send_to_machine"
            | "get_stitches"
            | "edit_stitches"
    )
}

pub fn only_reads(name: &str) -> bool {
    is_read_only_tool(name)
}

/// Empty `d` for a new design in its place: its fabric, hoop, machine and
/// the rest stay, and so does a picture that's being drawn over.
pub fn empty_for_the_same_job(d: &mut Document) {
    let old = std::mem::replace(d, Document::empty());
    d.reserve_uids_from(&old);
    d.settings = old.settings.clone();
    if !old.references.is_empty() {
        // (All of them or none: one that can't be carried is rare, and
        // undo has the document as it was.)
        let mut kept = d.clone();
        if kept.merge_references_from(&old).is_ok() {
            *d = kept;
        }
    }
}

/// Stable across renames, changes in measurements and object reordering.
/// Use the check's category when known, or the planner's specific reason.
pub type Problems = std::collections::HashSet<(Option<usize>, String)>;

fn problem(ed: &Editor, issue: &Issue) -> (Option<usize>, String) {
    let uid = issue.shape.and_then(|i| ed.doc.shapes.get(i)).map(|s| s.uid);
    let kind = crate::checks::guide_for(issue)
        .map(str::to_owned)
        .unwrap_or_else(|| problem_kind(&issue.message));
    (uid, kind)
}

/// A problem's message without its measurements (`Satin only # mm wide…`):
/// the same problem a little bigger or smaller isn't a new one.
pub fn problem_kind(message: &str) -> String {
    let mut out = String::with_capacity(message.len());
    let mut chars = message.chars().peekable();
    while let Some(c) = chars.next() {
        if c.is_ascii_digit() {
            if !out.ends_with('#') {
                out.push('#');
            }
        } else if matches!(c, '-' | '\u{2212}')
            && chars.peek().is_some_and(char::is_ascii_digit)
            && !out.ends_with(|l: char| l.is_alphanumeric() || l == '#')
        {
            // (A number's sign: the same problem the other side of the
            // hoop's middle isn't a new one either.)
        } else if c == '.' && out.ends_with('#') && chars.peek().is_some_and(char::is_ascii_digit) {
            // (A decimal point inside a number.)
        } else {
            out.push(c);
        }
    }
    out
}

/// A place 0–1 along an outline. (1 is the far end, not the start again.)
pub fn along(x: f64) -> f64 {
    if x == 1.0 {
        1.0 - 1e-9
    } else {
        x.rem_euclid(1.0)
    }
}

/// The color a thread route's line is drawn in: no thread's. A mint
/// green: where the thread is carried on, as red is where it's cut (and
/// not the yellow of a fill's direction line, which crosses a selected
/// fill beside it).
pub const ROUTE_RGB: [u8; 3] = crate::editor::draw::ROUTE_RGB;

pub fn simplify_pattern(lines: &mut crate::document::patterns::Lines) {
    // A curve comes flattened into many points: no more than
    // say its shape, and no more than a name holds.
    let mut tol = 0.03;
    while lines.iter().map(Vec::len).sum::<usize>() > 400 && tol < 0.1 {
        tol *= 1.6;
        *lines = lines
            .iter()
            .map(|l| {
                let pts: Vec<P> = l.iter().map(|&(x, y)| P::new(x, y)).collect();
                simplified(&pts, tol)
                    .iter()
                    .map(|q| (q.x, q.y))
                    .collect::<Vec<_>>()
            })
            .collect();
    }
}

/// A line with the points that don't change where it goes left out.
pub fn simplified(pts: &[P], tol: f64) -> Vec<P> {
    crate::design::simplify_line(pts, tol)
}

/// A batch step's argument that stands for an earlier step's result.
pub fn is_ref(v: &Value) -> bool {
    v.as_str()
        .is_some_and(|s| s.starts_with('$') && !s.starts_with("$$"))
}

/// The names of the objects a result says were added, if it says.
pub fn added_names(result: &Value) -> Vec<Value> {
    // (`made`: what break_into_columns and create_outlines turn objects into.)
    ["added", "made"]
        .iter()
        .filter_map(|k| result[*k].as_array())
        .flatten()
        .map(|o| o.get("name").cloned().unwrap_or_else(|| o.clone()))
        .collect()
}

/// A tool result's text.
pub fn text_of(r: &ToolResult) -> String {
    r.content
        .iter()
        .filter_map(|c| match c {
            Content::Text(t) => Some(t.as_str()),
            Content::Image(_) => None,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The arguments of a call to `name`, as the tool reads them. One it doesn't
/// take is refused (a misspelt `widht_mm` would otherwise be ignored without
/// a word), and so is one that isn't what the tool's schema says it is: read
/// as if it weren't there, `"dry_run": "true"` would be a real run.
pub fn check_args(specs: &Value, name: &str, args: &Value) -> Result<Value, String> {
    let Some(spec) = specs
        .as_array()
        .and_then(|a| a.iter().find(|t| t["name"] == name))
    else {
        return Ok(args.clone()); // unknown tools are reported by run_tool
    };
    let Some(obj) = args.as_object() else {
        return if args.is_null() {
            Ok(json!({}))
        } else {
            Err(format!("{name}: arguments must be an object"))
        };
    };
    let props = spec["inputSchema"]["properties"].as_object();
    let known = |k: &str| props.is_some_and(|p| p.contains_key(k));
    let unknown: Vec<&String> = obj.keys().filter(|k| !known(k)).collect();
    if unknown.is_empty() {
        for (k, v) in obj {
            if let Some(why) = misfit(&spec["inputSchema"]["properties"][k], v, k) {
                return Err(format!("{name}: {why}"));
            }
        }
        let mut args = args.clone();
        whole_numbers(&spec["inputSchema"], &mut args);
        return Ok(args);
    }
    let mut expected: Vec<&String> = props.map(|p| p.keys().collect()).unwrap_or_default();
    expected.sort();
    Err(format!(
        "{name} doesn't take {}. It takes: {}.",
        unknown
            .iter()
            .map(|k| format!("`{k}`"))
            .collect::<Vec<_>>()
            .join(", "),
        if expected.is_empty() {
            "no arguments".to_string()
        } else {
            expected
                .iter()
                .map(|k| format!("`{k}`"))
                .collect::<Vec<_>>()
                .join(", ")
        }
    ))
}

/// `v` with what an earlier step is to fill in ("$0.name") left out, to check
/// the rest of a step's arguments before any has run.
pub fn without_refs(v: &Value) -> Value {
    match v {
        v if is_ref(v) => Value::Null,
        Value::Array(items) => items.iter().map(without_refs).collect(),
        Value::Object(fields) => fields.iter().map(|(k, x)| (k.clone(), without_refs(x))).collect(),
        v => v.clone(),
    }
}

/// The JSON types a schema allows, its alternatives' included.
fn schema_types(schema: &Value) -> Vec<&str> {
    let own = match &schema["type"] {
        Value::String(t) => vec![t.as_str()],
        Value::Array(ts) => ts.iter().filter_map(Value::as_str).collect(),
        _ => Vec::new(),
    };
    let ways = schema["oneOf"].as_array().into_iter().flatten().flat_map(schema_types);
    own.into_iter().chain(ways).collect()
}

fn is_whole(v: &Value) -> bool {
    v.is_i64() || v.is_u64() || v.as_f64().is_some_and(|x| x.fract() == 0.0 && x.abs() < 1e15)
}

fn is_a(v: &Value, t: &str) -> bool {
    match t {
        "boolean" => v.is_boolean(),
        "number" => v.is_number(),
        "integer" => is_whole(v),
        "string" => v.is_string(),
        "array" => v.is_array(),
        "object" => v.is_object(),
        _ => v.is_null(),
    }
}

/// What's wrong with `v`, the argument called `at`, by its schema: that it's
/// the wrong kind of thing, or something in it is. (Which words and how large
/// a number a tool takes is for the tool to say, as many take more than their
/// schema lists. Null is an argument left out, as many clients send one.)
fn misfit(schema: &Value, v: &Value, at: &str) -> Option<String> {
    let types = schema_types(schema);
    if v.is_null() || types.is_empty() {
        return None;
    }
    if !types.iter().any(|t| is_a(v, t)) {
        let mut wanted: Vec<&str> = Vec::new();
        for t in types {
            let t = match t {
                "boolean" => "true or false",
                "number" => "a number",
                "integer" => "a whole number",
                "string" => "text",
                "array" => "a list",
                "object" => "an object",
                _ => continue,
            };
            if !wanted.contains(&t) {
                wanted.push(t);
            }
        }
        let wanted = match wanted.split_last() {
            Some((last, rest)) if !rest.is_empty() => format!("{} or {last}", rest.join(", ")),
            _ => wanted.concat(),
        };
        let given = match v {
            Value::Array(_) => "a list".to_string(),
            Value::Object(_) => "an object".to_string(),
            v => {
                let said = v.to_string();
                match said.char_indices().nth(40) {
                    Some((cut, _)) => format!("{}…", &said[..cut]),
                    None => said,
                }
            }
        };
        return Some(format!("`{at}` must be {wanted}, not {given}"));
    }
    if let Some(ways) = schema["oneOf"].as_array() {
        // (Wrong in every way it could be: what's wrong in the one it is.)
        let wrong: Vec<Option<String>> = ways
            .iter()
            .filter(|w| schema_types(w).iter().any(|t| is_a(v, t)))
            .map(|w| misfit(w, v, at))
            .collect();
        return wrong.into_iter().collect::<Option<Vec<_>>>()?.into_iter().next();
    }
    match v {
        Value::Array(items) => items
            .iter()
            .enumerate()
            .find_map(|(i, x)| misfit(&schema["items"], x, &format!("{at}[{i}]"))),
        Value::Object(fields) => fields
            .iter()
            .find_map(|(k, x)| misfit(&schema["properties"][k], x, &format!("{at}.{k}"))),
        _ => None,
    }
}

/// Write the whole numbers in `v` as such where its schema asks for one:
/// some clients send 3 as 3.0, which a tool counting in whole numbers
/// wouldn't read.
fn whole_numbers(schema: &Value, v: &mut Value) {
    let types = schema_types(schema);
    match v {
        Value::Number(n) if n.is_f64() && types.contains(&"integer") && !types.contains(&"number") => {
            if is_whole(v) {
                *v = json!(v.as_f64().unwrap_or(0.0) as i64);
            }
        }
        Value::Array(items) => {
            let ways = schema["oneOf"].as_array().into_iter().flatten().chain([schema]);
            for items_schema in ways.map(|w| &w["items"]).filter(|s| !s.is_null()) {
                items.iter_mut().for_each(|x| whole_numbers(items_schema, x));
            }
        }
        Value::Object(fields) => {
            for (k, x) in fields {
                whole_numbers(&schema["properties"][k], x);
            }
        }
        _ => {}
    }
}

/// Field `key` of `v`: an element, by number, of an array.
pub fn field<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    match key.parse::<usize>() {
        Ok(i) if v.is_array() => v.get(i),
        _ => v.get(key),
    }
}

/// Replace "$N.path" strings in `v` by that field of step N's result.
pub fn resolve_refs(v: &Value, results: &[Value]) -> Result<Value, String> {
    Ok(match v {
        // "$$…" is a literal "$…".
        Value::String(s) if s.starts_with("$$") => Value::String(s[1..].to_string()),
        Value::String(s) if s.starts_with('$') => {
            let body = &s[1..];
            let (step, path) = body.split_once('.').unwrap_or((body, ""));
            let Ok(n) = step.parse::<usize>() else {
                return Ok(v.clone());
            };
            let mut cur = results
                .get(n)
                .ok_or(format!("{s}: there is no earlier step {n}"))?;
            for (k, key) in path.split('.').filter(|k| !k.is_empty()).enumerate() {
                // (A step that added one object: "$N.name" is its name, as
                // for a tool that answers with the object itself.)
                // (Whether the step answered in full, each object with
                // its name, or tersely, with the names alone; and `made`
                // as well as `added`, as `added_names` reads them.)
                let only_added = || {
                    let all: Vec<&Value> = ["added", "made"]
                        .iter()
                        .filter_map(|a| cur.get(*a).and_then(Value::as_array))
                        .flatten()
                        .collect();
                    match all.as_slice() {
                        [one] if k == 0 => field(one, key)
                            .or_else(|| (key == "name" && one.is_string()).then_some(*one)),
                        _ => None,
                    }
                };
                cur = match field(cur, key).or_else(only_added) {
                    Some(v) => v,
                    None => {
                        let has: Vec<String> = cur
                            .as_object()
                            .map(|o| o.keys().map(|k| format!("`{k}`")).collect())
                            .unwrap_or_default();
                        // (A terse step lists what it added by name alone.)
                        let named = cur
                            .get("added")
                            .and_then(Value::as_array)
                            .and_then(|a| a.first())
                            .is_some_and(Value::is_string);
                        let eg = if named { "added.0" } else { "added.0.name" };
                        return Err(if has.is_empty() {
                            format!("{s}: step {n}'s result has no `{key}`")
                        } else {
                            format!(
                                "{s}: step {n}'s result has no `{key}`; it has {} (an object it added is \"${n}.{eg}\")",
                                has.join(", ")
                            )
                        });
                    }
                };
            }
            cur.clone()
        }
        Value::Array(a) => Value::Array(
            a.iter()
                .map(|x| resolve_refs(x, results))
                .collect::<Result<_, _>>()?,
        ),
        Value::Object(o) => Value::Object(
            o.iter()
                .map(|(k, x)| Ok((k.clone(), resolve_refs(x, results)?)))
                .collect::<Result<_, String>>()?,
        ),
        other => other.clone(),
    })
}

pub fn hex(c: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

/// How many subpaths object `s` is drawn as.
pub fn rails_count(s: &crate::svg::Shape) -> usize {
    match &s.geometry {
        Geometry::Stroke { lines, .. } => lines.len(),
        Geometry::Fill { rings, .. } => rings.len(),
    }
}

/// `color_stops` as an agent gives them, in order of place.
fn color_stops(v: &Value) -> Option<Vec<crate::params::FadeStop>> {
    let mut stops = v
        .as_array()?
        .iter()
        .map(|s| {
            let at = s.get("at")?.as_f64().filter(|a| (0.0..=100.0).contains(a))?;
            let color = match s.get("color") {
                None | Some(Value::Null) => None,
                Some(c) => Some(c.as_str().and_then(parse_hex)?),
            };
            let opacity = match s.get("opacity") {
                None | Some(Value::Null) => 100.0,
                Some(o) => o.as_f64().filter(|o| (0.0..=100.0).contains(o))?,
            };
            Some(crate::params::FadeStop { color, at, opacity })
        })
        .collect::<Option<Vec<_>>>()?;
    stops.sort_by(|a, b| a.at.total_cmp(&b.at));
    ((2..=crate::params::MAX_FADE_STOPS).contains(&stops.len()) && stops.iter().any(|s| s.color.is_none()))
        .then_some(stops)
}

/// More of `set_object`'s settings, its motif's among them (and start_mm and
/// end_mm), added to its schema (a `json!` that big runs out of macro
/// recursion).
pub fn with_more_props(mut tool: Value) -> Value {
    // (And these, on their own for the same reason.)
    let satins = json!({
        "satin_directions_mm": { "type": ["array", "null"], "maxItems": 64, "items": { "type": "array", "minItems": 2, "maxItems": 2, "items": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2 } }, "description": "Satin on a filled shape: which way its stitches lie (the Stitch Direction lines). Lines [[[x1, y1], [x2, y2]], …] in mm from the hoop center, each drawn right across the column along a stitch; the stitches turn smoothly from one to the next. For stitches that stay parallel all along a column, draw one near each end as well as one in the middle: a single line lets them fan out toward the ends. In place of the ones it has; null or []: ZigZag chooses again. get_design lists the ones set." },
        "satin_breaks_mm": { "type": ["array", "null"], "maxItems": 64, "items": { "type": "array", "minItems": 2, "maxItems": 2, "items": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2 } }, "description": "Satin on a filled shape: where it breaks into separate columns (Virtual Divisions). Lines [[[x1, y1], [x2, y2]], …] in mm from the hoop center, each right across the shape from edge to edge (its ends go to the outline). A part between breaks is a column of its own, with a direction of its own: give one for each in satin_directions_mm, or it follows the stitches there now. In place of the ones it has; null or []: ZigZag chooses again." },
        "satin_style": { "type": ["string", "null"], "enum": ["satin", "s", "zigzag", null], "description": "The pattern a satin's stitches make: satin (the default; null puts it back), each stitch straight across; s, each split into a shallow S, a curvy, less shiny texture; zigzag, a light, open column." },
        "satin_threads": { "type": ["array", "null"], "minItems": 2, "maxItems": 4, "items": { "type": "string" }, "description": "Satin in several threads: two to four colors #rrggbb, a strip of the column each, side by side across its width. Null: one thread, the object's color." },
    });
    let extra = json!({
        "color_stops": { "type": ["array", "null"], "minItems": 2, "maxItems": 8, "items": { "type": "object", "properties": { "at": { "type": "number", "minimum": 0, "maximum": 100 }, "color": { "type": "string" }, "opacity": { "type": "number", "minimum": 0, "maximum": 100 } }, "required": ["at"] }, "description": "Fill: a gradient across the shape, at right angles to its rows, from thread to thread, to bare cloth, or both. Each stop has at (percent of the way across), color (#rrggbb; left out for the object's own color, which one stop must be) and opacity (percent of the rows sewn there: 100 unless given, 0 bare cloth). A sunset on color #702090: [{\"at\": 0}, {\"at\": 40, \"color\": \"#e05020\"}, {\"at\": 100, \"color\": \"#f0d040\"}]. One that also thins out to nothing: add \"opacity\": 0 to the last. Stops nearer together change faster. All opaque, the threads share one fill's rows, so it's as solid as a plain fill (underlay and patterns included) and needs no base under it. With any less than 100, what's under it shows and it has no underlay, as with fade, whose place it takes. Each color is one more thread change. Null: none." },
        "texture": { "type": ["string", "null"], "enum": ["standard", "natural", "fur", "thread_painting", null], "description": "Fill preset. Sets stagger, randomness, feather_mm, feather_side and feather_position before individual overrides. Fur feathers both ends, thread_painting just the end. Both feather inside by default." },
        "stagger": { "type": ["integer", "null"], "minimum": 1, "maximum": 8, "description": "Fill rows before the needle pattern repeats, usually 4. Use 1 to align." },
        "satin_edge_a_pct": { "type": ["number", "null"], "minimum": 0, "maximum": 40, "description": "Vary the first edge by this percentage of the satin width, capped at 2 mm. Repeatable, independent of auto-split." },
        "satin_edge_b_pct": { "type": ["number", "null"], "minimum": 0, "maximum": 40, "description": "Variation on the second satin edge, in percent." },
        "contour_follow": { "type": ["string", "null"], "enum": ["shape", "circle", null], "description": "Contour: what its rows go round. Shape: the outline, inward. Circle: round the middle (or the start point) in circles, cut off at the outline. Each as rings or, with spiral, wound as a spiral. Null: circle for a spiral, shape for rings." },
        "contour_rows": { "type": ["string", "null"], "enum": ["even", "flexible", null], "description": "Contour that follows the shape: even rows (the default) are spacing_mm apart everywhere. Flexible ones are each a smaller copy of the outline, closer where it's narrow; a shape with no point that sees all of its outline (an H, one with a hole) gets even ones." },
        "contour_rings": { "type": ["string", "null"], "enum": ["sewn", "cut", null], "description": "Contour as rings: sewn, a short stitch leads from each to the next; cut, each is tied off and the thread cut, so nothing shows between them. Null: sewn where they're near enough, about 4 mm apart at most." },
        "contour_start": { "type": ["string", "null"], "enum": ["center", "edge", null], "description": "Contour as a spiral: begins in the middle and winds outward (center, the default) or at the outline and winds inward." },
        "ripple_rows": { "type": ["integer", "null"], "minimum": 2, "maximum": 100, "description": "On a two-rail ripple, total running stitch rows including both edges." },
        "ripple_reverse": { "type": ["boolean", "null"], "description": "Sew the two-rail ripple in reverse order." },
        "split_randomness": { "type": ["number", "null"], "minimum": 0, "maximum": 100, "description": "Satin: how much where long stitches are split varies from stitch to stitch, percent (default 0: a regular stagger). About 25 or more breaks up a moire or lines down a wide satin; no stitch gets longer than split_mm, and there can be a few more of them. Needs auto-split on." },
        "randomness": { "type": ["number", "null"], "minimum": 0, "maximum": 100, "description": "Fill stitch length and position variation in percent. Repeatable." },
        "feather_mm": { "type": ["number", "null"], "minimum": 0, "maximum": 5, "description": "Maximum variation of fill row ends in mm. Zero for crisp edges." },
        "feather_position": { "type": ["string", "null"], "enum": ["inside", "outside", null], "description": "Inside (default) shortens rows within the shape. Outside extends the tips beyond the outline." },
        "feather_side": { "type": ["string", "null"], "enum": ["start", "end", "both", null], "description": "Which end to feather along the fill direction, independent of sewing order." },
        "fill_underlay": { "description": "Fill underlay passes: \"walk\", a run just inside the edge, and \"rows\", sparse rows across the fill's. Or \"auto\": what the fabric needs, rows on standard and both on the others. An empty list is none.", "oneOf": [{ "type": "array", "items": { "type": "string", "enum": ["walk", "rows"] } }, { "type": "string", "enum": ["auto"] }] },
        "motif": { "description": "A motif, drawn by you: a few open lines, repeated over the shape on a tile grid. On a fill it's a patterned fill (Program Split): the rows stay a solid fill and the needle also goes down wherever a row crosses a motif line, so the motif shows as a texture; lines running along the rows (the fill's angle) don't show. On kind motif, copies are sewn as rows of open running stitch, each copy's last point joined straight to the next copy's first, one tile to the right: draw it from its left edge to its right at the same height to chain cleanly (a wave, a zigzag, a loop). Give the lines in mm, [[[x, y], …], …], y down, laid out from their top-left corner; or SVG path data in mm (\"M0 2 C1 0 2 0 3 2\"); or the name of an object whose path becomes the motif (draw it first with add_svg, then delete it); null removes it. The result's motif_problems says what won't sew as drawn. Look at it with render_preview.", "oneOf": [{ "type": "array", "items": { "type": "array", "items": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2 }, "minItems": 2 }, "maxItems": 40 }, { "type": "string" }, { "type": "integer" }, { "type": "null" }] },
        "underlay_spacing_mm": { "type": ["number", "null"], "description": "Distance in mm between fill underlay rows or satin zigzag peaks (0.5 to 5). Smaller means denser. Null restores the automatic spacing." },
        "underlay_inset_mm": { "type": ["number", "null"], "description": "How far inside the shape's edge the underlay runs, 0 to 3 mm (0: on the edge; null: the stock 0.4). Satin: the contour and zigzag underlay (the center walk is on the middle), held to a quarter of the column's width so the two sides never cross. Fill: the underlay rows and edge walk. A tighter inset keeps the underlay from showing through at the edge; a looser one, from pushing the edge out." },
        "underlay_length_mm": { "type": ["number", "null"], "description": "One length in mm (1 to 7) for all active fill passes or satin center and contour. Null restores each default (2 mm edge walk, 3 mm rows, 2.5 mm satin). When the two fill lengths differ, settings reports null and lists both in underlay_lengths_mm." },
        "underlay_angle_deg": { "type": ["number", "null"], "description": "Fill underlay row angle relative to the top fill direction in degrees (-90 to 90; null restores 90, perpendicular to the top fill)." },
        "satin_brush": { "type": ["string", "null"], "enum": ["round", "flat", "oval", "tapered", null], "description": "The brush a satin stroke or border is drawn with; width_mm is its widest. Round (the default; null puts it back): one width all along. Flat: a nib held at 45 degrees, as in calligraphy, wide one way and half as wide the other. Oval: the same, softer, widest on upright lines. Tapered: thin at both ends. The nib turns with the object. A satin between two rails, and the columns of a filled shape, aren't changed by it." },
        "applique_cover": { "type": ["string", "null"], "enum": ["satin", "e", "v", null], "description": "An appliqué's cover stitch, over the fabric's raw edge (PE-Design's covering stitch). Satin (the default; null puts it back): a satin column, width_mm wide. E: E stitch (blanket stitch), a running line on the edge with straight prongs into the piece. V: V stitch, the same line with a V into the piece every so often. For E and V, width_mm is how far the prongs reach in (1 to 6) and spacing_mm how far apart they are (1.5 to 10). E and V hold the piece down themselves, so no tack-down is sewn with them. Choosing another cover puts width_mm and spacing_mm back to that cover's own." },
        "applique_tack": { "type": ["string", "null"], "enum": ["off", "zigzag", "e", "v", "run", null], "description": "An appliqué's tack-down, which holds the piece before it's trimmed (with a satin cover only: an E or V cover has none). Zigzag (the default; null puts it back): a narrow zigzag on the edge. E or V: E or V stitch on the edge, prongs into the piece. Run: a running line 1 mm inside the edge, so it catches the piece even if it shifted. Off: no tack-down and no stop for it; the piece is cut to shape before it's laid down." },
        "applique_material": { "type": ["boolean", "null"], "description": "An appliqué first sews its outline on the appliqué fabric, then stops so the piece can be cut out on that line (PE-Design's Appliqué material step). false or null: not sewn (the default)." },
        "applique_place_twice": { "type": ["boolean", "null"], "description": "An appliqué's placement line is sewn there and back, so it's easier to see. false or null: once (the default)." },
        "applique_distance_mm": { "type": ["number", "null"], "description": "How far an appliqué made by add_applique_around reaches past the design it's under, mm (0.5 to 30; null: 3, the usual). It's drawn again from the design's outline as it was then, so it can go in as well as out. Only for one whose own outline hasn't been changed since (get_design shows the setting then)." },
        "satin_corner": { "type": ["string", "null"], "enum": ["auto", "hand", "mitre", "cap", null], "description": "How a satin stroke or border turns the sharp corners of its line (45 to 150 degrees of turn), as Pulse names them. Auto (the default; null puts it back): one column all the way round, its stitches fanning round the inside. Hand (Hand Sewn Corner): the column into the corner runs on square to the far side of the next, which starts square against it. Mitre (Mitered Corner): both columns end on the line from the inside of the corner to its outside point, their stitches square and meeting along it. Cap (Capped Corner): both end square where they meet inside, and a cap of its own covers the corner, its point cut off. A tapered brush always turns as Auto does." },
        "satin_brush_angle": { "type": ["number", "null"], "description": "The angle a flat or an oval satin_brush's edge is held at, degrees, like a calligraphy pen: 0 lying flat, 90 upright, anticlockwise as it's seen (45 leans like a slash). Lines across the edge sew at width_mm, lines along it thin. null: the brush's own (flat 45, oval 0). Choosing another satin_brush puts it back to that brush's own. Turning the object turns it too." },
        "satin_position_pct": { "type": ["number", "null"], "description": "Where a satin stroke or border sits on its line, 0 to 100: 0 all outside the edge, 50 centered on it (the default; null puts it back), 100 all inside. On a closed shape or a border, 100 is always inside. On an open line, 100 is left of the way it runs from its start to its end (a line drawn left to right goes up), and 100 − x puts it on the other side. An appliqué's cover takes it too, held to 25 to 75 (less on a cover under 3 mm wide) so it always covers the fabric's raw edge and the tack-down, which stay on the edge; get_design gives the position it's sewn at. A satin between two rails, and the columns of a filled shape, aren't moved by it." },
        "tile_mm": { "type": ["array", "null"], "items": { "type": "number" }, "minItems": 2, "maxItems": 2, "description": "The motif's tile [width, height] in mm: how far apart its copies are (2 to 50). Null: the motif's own size, so copies touch." },
        "layout": { "type": ["string", "null"], "enum": ["grid", "brick", "brickcol", "hex", "hexcol", null], "description": "How the motif's tiles are laid out: grid, brick (every other row shifted half a tile; the default), brickcol (columns shifted), hex or hexcol." },
        "pattern_only": { "type": ["boolean", "null"], "description": "On a fill with a motif: needle points only where the motif is, and where a stitch would be longer than length_mm without one (12 unless it's set, the longest machines take). The motif shows clearly, in long loose stitches that can snag: lower length_mm to shorten them. Off (the default): the fill's own needle points too." },
        "direction_mm": { "description": "Fill: a direction line its rows follow instead of one angle (along a leaf, round a bend, in waves): the points [[x, y], …] (mm from the hoop center) of a line laid across or along the fill, two to 64 of them; a point it curves through is [x, y, in_x, in_y, out_x, out_y], its two handles each from the point. The rows lie along the line where it passes and turn with it. Two plain points are just an angle. \"follow\": the line is laid down the middle of the shape, end to end, so the rows run the way the shape does (Follow Shape; not for a ring, which has no ends). \"arc\", \"peak\" or \"wave\": a line of that shape laid across the fill at its angle, from side to side through its middle, so its rows run in arcs (an arc of a circle, as far round as its rows follow, up to half a circle), chevrons or an S; the same again on that fill lays it the other way (the Stitch panel's Arc, Peak and Wave). [] or null: no line, rows straight at the fill's angle (Straight there). get_design gives a fill's line back as `direction_mm`.", "oneOf": [{ "type": "array", "items": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 6 }, "maxItems": 64 }, { "type": "string", "enum": ["follow", "arc", "peak", "wave"] }, { "type": "null" }] },
        "contour_corners": { "type": ["string", "null"], "enum": ["round", "sharp", null], "description": "Contour that follows the shape in even rows: how they pass a corner into the shape, as at the top of a heart: round it in a curve, or with a sharp corner of their own (which may divide a spiral, a heart into two). Null: round where the corner is sharper than square." },
        "contour_center_mm": { "type": ["array", "null"], "items": { "type": "number" }, "minItems": 2, "maxItems": 2, "description": "Contour in circles: what they go round, as a point [x, y] in mm from the hoop center. It moves with the object. Null: the middle of the shape." },
        "contour_join_mm": { "type": ["array", "null"], "items": { "type": "number" }, "minItems": 2, "maxItems": 2, "description": "Contour as rings: where they're joined, as a point [x, y] in mm from the hoop center, moved to the nearest point of the object's outline. The joins go as near it as they can without leaving the shape. Null: where the rings are close together." },
        "start_mm": { "type": ["array", "null"], "items": { "type": "number" }, "minItems": 2, "maxItems": 2, "description": "Where sewing starts, as a point [x, y] in mm from the hoop center: moved to the nearest point of the object's outline, and kept as start. Null: the planner chooses." },
        "end_mm": { "type": ["array", "null"], "items": { "type": "number" }, "minItems": 2, "maxItems": 2, "description": "Where sewing ends, as a point [x, y] in mm from the hoop center: moved to the nearest point of the object's outline, and kept as end. Null: the planner chooses (for a join or a link, the point nearest the next object)." },
    });
    for more in [extra, satins] {
        if let (Some(props), Value::Object(more)) = (tool["inputSchema"]["properties"].as_object_mut(), more) {
            props.extend(more);
        }
    }
    tool
}

/// Lines `[[[x1, y1], [x2, y2]], …]` (mm) in design units: None where `key`
/// isn't given, and none of them for null.
fn lines_mm(args: &Value, key: &str) -> Result<Option<Vec<[P; 2]>>, String> {
    let point = |v: &Value| {
        let q = v.as_array().filter(|q| q.len() == 2)?;
        let n = |v: &Value| v.as_f64().filter(|x| x.abs() <= 1000.0).map(|x| x * 10.0);
        Some(P::new(n(&q[0])?, n(&q[1])?))
    };
    match args.get(key) {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(Vec::new())),
        Some(v) => v
            .as_array()
            .filter(|a| a.len() <= 64)
            .and_then(|a| {
                a.iter()
                    .map(|l| {
                        let l = l.as_array().filter(|l| l.len() == 2)?;
                        Some([point(&l[0])?, point(&l[1])?])
                    })
                    .collect()
            })
            .map(Some)
            .ok_or(format!("{key} must be up to 64 lines [[[x1, y1], [x2, y2]], …] in mm, or null")),
    }
}

pub fn mm(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// `e` with its lengths `k` times as long: between the millimetres an
/// agent gives them in and the design's units. (Not as for a path made
/// bigger, `Effect::scaled`: Roughen's detail is points per centimetre
/// either way.)
pub fn effect_lengths(e: &crate::distort::Effect, k: f64) -> crate::distort::Effect {
    use crate::distort::Effect;
    let mut out = e.scaled(k);
    if let (Effect::Roughen { detail: to, .. }, Effect::Roughen { detail, .. }) = (&mut out, e) {
        *to = *detail;
    }
    out
}

/// How far an appliqué is to reach past its design (mm), as `key` says:
/// null, the usual distance.
fn around_mm(args: &Value, key: &str) -> Result<Option<f64>, String> {
    let range = super::around::RANGE_MM;
    match args.get(key) {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(super::around::USUAL_MM)),
        Some(v) => match v.as_f64().filter(|d| range.contains(d)) {
            Some(mm) => Ok(Some(mm)),
            None => Err(format!("`{key}` must be a number from {} to {}", range.start(), range.end())),
        },
    }
}

/// An effect as agents read it: its name and settings (`Effect::text`),
/// lengths in mm, to a ten-thousandth (0.6 mm comes back as 0.6, not as
/// what tenths of a unit make of it).
pub fn effect_words(e: &crate::distort::Effect) -> String {
    let round = |n: &str| match n.parse::<f64>() {
        Ok(x) => ((x * 1e4).round() / 1e4).to_string(),
        Err(_) => n.to_string(),
    };
    let words: Vec<String> = effect_lengths(e, 0.1)
        .text()
        .split(' ')
        .map(|w| match w.split_once('=') {
            Some((key, v)) => format!("{key}={}", v.split(',').map(round).collect::<Vec<_>>().join(",")),
            None => w.to_string(),
        })
        .collect();
    words.join(" ")
}

pub fn issue_json(i: &Issue, names: &[String]) -> Value {
    json!({
        "level": match i.level { Level::Error => "error", Level::Warning => "warning", Level::Info => "note" },
        "object": i.shape.and_then(|s| names.get(s).cloned()),
        "index": i.shape,
        "at_mm": i.at.map(|p| [mm(p.x / 10.0), mm(p.y / 10.0)]),
        "message": i.message,
        // (What it is and how to fix it, for the person: a page to point them at.)
        "guide": crate::checks::guide_for(i).map(crate::checks::guide_url),
    })
}

/// MCP tools that strictly read state without mutating the document,
/// selection, undo/redo stacks, or tabs.
pub fn is_read_only_tool(name: &str) -> bool {
    matches!(
        name,
        "get_design"
            | "get_cuts"
            | "get_path"
            | "get_stitches"
            | "measure_stitching"
            | "compare_original"
            | "list_documents"
            | "list_machines"
            | "gui_guide"
            | "list_fonts"
            | "render_preview"
            | "get_annotations"
            | "check_design"
            | "review_design"
            | "get_svg"
            | "machine_status"
            | "reference_shapes"
    )
}

/// Tools that may switch/open/close tabs or directly read/modify `ed.redo`,
/// so `run_tool_caught` must keep `ed.redo` live across the call.
pub fn must_keep_redo_live(name: &str) -> bool {
    matches!(
        name,
        "open_file" | "switch_document" | "new_document" | "batch" | "undo" | "redo" | "__panic__"
    )
}

/// The most steps one `batch` call takes. (An agent recoloring or
/// restitching a traced picture piece by piece sends many: 64 was hit by
/// honest work.)
pub const BATCH_STEPS: usize = 256;

/// Which of `names` someone means by `asked`: the ones called exactly that,
/// or, where none is, those that are but for capitals ("A" and "a" can be two
/// objects). More than one is for whoever asked to choose between.
fn called<'a>(names: impl Iterator<Item = &'a str> + Clone, asked: &str) -> Vec<usize> {
    let which = |is: &dyn Fn(&str) -> bool| -> Vec<usize> {
        names.clone().enumerate().filter(|(_, x)| is(x)).map(|(i, _)| i).collect()
    };
    let exact = which(&|x| x == asked);
    if !exact.is_empty() {
        return exact;
    }
    let lower = asked.to_lowercase();
    which(&|x| x.to_lowercase() == lower)
}

impl Workspace {
    /// Resolve an object reference: index, exact name, or a unique partial name.
    pub fn resolve(&self, ed: &Editor, v: Option<&Value>) -> Result<usize, String> {
        let n = ed.doc.shapes.len();
        match v {
            Some(Value::Number(x)) => {
                let i = x
                    .as_u64()
                    .ok_or("object index must be a non-negative integer")?
                    as usize;
                if i < n {
                    Ok(i)
                } else {
                    Err(format!(
                        "no object {i}; there are {n} (0..{})",
                        n.saturating_sub(1)
                    ))
                }
            }
            Some(Value::String(s)) => {
                let several = |hits: &[usize]| {
                    format!(
                        "'{s}' matches several objects: {}",
                        hits.iter()
                            .map(|&i| ed.names[i].clone())
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                };
                let names = || ed.names.iter().map(String::as_str);
                let by_name = called(names(), s);
                if let [i] = by_name[..]
                    && ed.names[i] == *s
                {
                    return Ok(i);
                }
                if let Some(i) = ed.doc.shapes.iter().position(|x| x.id == *s) {
                    return Ok(i);
                }
                match by_name[..] {
                    [i] => return Ok(i),
                    [] => {}
                    _ => return Err(several(&by_name)),
                }
                // The name as it's written in an id: `Face_mask`, or the whole
                // id with its settings (`Face_mask_fill_a=45`), for "Face mask".
                // An agent that wrote the SVG knows its objects by those.
                let words = crate::svg::name_words(s).join(" ");
                let words = if words.is_empty() { s.clone() } else { words };
                match called(names(), &words)[..] {
                    [i] => return Ok(i),
                    [] => {}
                    ref hits => return Err(several(hits)),
                }
                let lower = words.to_lowercase();
                let hits: Vec<usize> = ed.names
                    .iter()
                    .enumerate()
                    .filter(|(_, x)| x.to_lowercase().contains(&lower))
                    .map(|(i, _)| i)
                    .collect();
                match hits.as_slice() {
                    [i] => Ok(*i),
                    [] => Err(no_object_named(s, &ed.names)),
                    _ => Err(several(&hits)),
                }
            }
            _ => Err("`object` must be an index or a name".into()),
        }
    }

    pub fn object_json(&self, ed: &Editor, i: usize) -> Value {
        let s = &ed.doc.shapes[i];
        let f = ed.doc.settings.fabric();
        let p = &s.params;
        let kind = p.kind.unwrap_or(Kind::Fill);
        let b = shape_bounds(s);
        let mut settings = serde_json::Map::new();
        if let Some(via) = &p.via {
            // (A point it curves through: its two handles after it, each
            // from the point.)
            let via: Vec<Value> = via
                .iter()
                .map(|q| {
                    if q.h_in == (0.0, 0.0) && q.h_out == (0.0, 0.0) {
                        json!([q.x, q.y])
                    } else {
                        json!([q.x, q.y, q.h_in.0, q.h_in.1, q.h_out.0, q.h_out.1])
                    }
                })
                .collect();
            settings.insert("route_mm".into(), Value::Array(via));
        }
        match kind {
            Kind::Fill => {
                settings.insert("angle".into(), json!(p.fill_angle()));
                if let Some(line) = crate::design::fill_line_path(s) {
                    // (As set_object takes it: a point it curves through
                    // with its two handles after it, each from the point.)
                    let r = |v: f64| mm(v / 10.0);
                    let pts: Vec<Value> = line
                        .anchors
                        .iter()
                        .map(|a| {
                            if a.has_handles() {
                                let (i, o) = (a.h_in - a.p, a.h_out - a.p);
                                json!([r(a.p.x), r(a.p.y), r(i.x), r(i.y), r(o.x), r(o.y)])
                            } else {
                                json!([r(a.p.x), r(a.p.y)])
                            }
                        })
                        .collect();
                    settings.insert("direction_mm".into(), Value::Array(pts));
                }
                settings.insert("spacing_mm".into(), json!(p.fill_spacing(&f)));
                let texture = p.fill_texture();
                if texture != crate::stitch::fill::Texture::STANDARD {
                    settings.insert("stagger".into(), json!(texture.stagger));
                    settings.insert("randomness".into(), json!(texture.randomness));
                    settings.insert("feather_mm".into(), json!(texture.feather_mm));
                    settings.insert("feather_side".into(), json!(texture.side.name()));
                    settings.insert("feather_position".into(), json!(texture.position.name()));
                }
                if p.fill_fade() != 0.0 {
                    settings.insert("fade".into(), json!(p.fill_fade() * 100.0));
                }
                if let Some(stops) = p.fill_stops() {
                    let stops = stops.iter().map(|s| {
                        let mut stop = json!({ "at": s.at });
                        if let Some(c) = s.color {
                            stop["color"] = json!(hex(c));
                        }
                        if s.opacity < 100.0 {
                            stop["opacity"] = json!(s.opacity);
                        }
                        stop
                    });
                    settings.insert("color_stops".into(), Value::Array(stops.collect()));
                }
                settings.insert("length_mm".into(), json!(p.fill_len(&f)));
                settings.insert("pull_mm".into(), json!(p.fill_pull(&f)));
                settings.insert("underlay_inset_mm".into(), json!(p.underlay_inset_mm()));
                settings.insert("underlay_spacing_mm".into(), json!(p.underlay_spacing_mm(f.fill_underlay_spacing)));
                let passes = p.fill_underlay_for(&f);
                if passes != 0 {
                    settings.insert("underlay_length_mm".into(), json!(p.fill_underlay_len_mm(passes)));
                    settings.insert("underlay_length_auto".into(), json!(p.underlay_len.is_none()));
                    if passes == (fill_underlay::WALK | fill_underlay::ROWS) {
                        settings.insert("underlay_lengths_mm".into(), json!({
                            "walk": p.fill_underlay_len_mm(fill_underlay::WALK),
                            "rows": p.fill_underlay_len_mm(fill_underlay::ROWS),
                        }));
                    }
                }
                if passes & fill_underlay::ROWS != 0 {
                    settings.insert("underlay_angle_deg".into(), json!(p.underlay_angle_deg()));
                }
                // (What's sewn: none under a fill that fades.)
                settings.insert("underlay".into(), json!(passes != 0));
                settings.insert("fill_underlay".into(), json!(fill_underlay::names(passes)));
                settings.insert("fill_underlay_auto".into(), json!(p.fill_underlay.is_none()));
            }
            Kind::Satin => {
                let w = crate::editor::objects::mean_satin_width(s);
                let ul = p.satin_underlay_for(&f, w);
                let names: Vec<&str> = [
                    (underlay::CENTER, "center"),
                    (underlay::CONTOUR, "contour"),
                    (underlay::ZIGZAG, "zigzag"),
                ]
                .iter()
                .filter(|(b, _)| ul & b != 0)
                .map(|(_, n)| *n)
                .collect();
                if !s.is_stitched_area() {
                    settings.insert("mean_width_mm".into(), json!(mm(w)));
                }
                if matches!(s.geometry, Geometry::Fill { .. }) {
                    settings.insert("border".into(), json!(p.is_border()));
                    settings.insert("cut".into(), json!(p.satin_cut()));
                    settings.insert("mitred".into(), json!(p.satin_mitred()));
                    // (Overlapping strokes aren't offered; said only of an
                    // object a file has them on.)
                    if p.satin_overlap() {
                        settings.insert("overlap".into(), json!(true));
                    }
                }
                settings.insert("spacing_mm".into(), json!(p.satin_spacing(&f)));
                settings.insert("pull_mm".into(), json!(p.satin_pull(&f)));
                settings.insert("underlay_inset_mm".into(), json!(p.underlay_inset_mm()));
                settings.insert("underlay_spacing_mm".into(), json!(p.underlay_spacing_mm(crate::params::defaults::ZIGZAG_SPACING_MM)));
                if ul & (underlay::CENTER | underlay::CONTOUR) != 0 {
                    let len = p.underlay_len_mm(crate::params::defaults::SATIN_UNDERLAY_LEN_MM);
                    settings.insert("underlay_length_mm".into(), json!(len));
                    settings.insert("underlay_length_auto".into(), json!(p.underlay_len.is_none()));
                }
                settings.insert("satin_position_pct".into(), json!(p.satin_position_pct()));
                if let Some(brush) = p.satin_brush {
                    settings.insert("satin_brush".into(), json!(brush.name()));
                }
                if let Some(corner) = p.satin_corner {
                    settings.insert("satin_corner".into(), json!(corner.name()));
                }
                if let Some(angle) = p.satin_brush_angle() {
                    settings.insert("satin_brush_angle".into(), json!((angle * 10.0).round() / 10.0));
                }
                settings.insert("satin_underlay".into(), json!(names));
                settings.insert(
                    "satin_underlay_auto".into(),
                    json!(p.satin_underlay.is_none()),
                );
                settings.insert("short_stitches".into(), json!(p.short_stitches_on()));
                settings.insert("split_mm".into(), json!(p.satin_split().unwrap_or(0.0)));
                settings.insert("split_randomness".into(), json!(p.satin_split_random_pct()));
                settings.insert("satin_edge_a_pct".into(), json!(p.edge_a.unwrap_or(0.)));
                settings.insert("satin_edge_b_pct".into(), json!(p.edge_b.unwrap_or(0.)));
                settings.insert("lean".into(), json!(p.satin_lean()));
                settings.insert("even".into(), json!(p.satin_even()));
                if let Some(style) = p.style {
                    settings.insert("satin_style".into(), json!(style.name()));
                }
                if let Some(colors) = &p.colors {
                    settings.insert("satin_threads".into(), json!(colors.iter().map(|&c| hex(c)).collect::<Vec<_>>()));
                }
                if let Some(g) = s.guides() {
                    for (key, lines) in [("satin_directions_mm", &g.angle_lines), ("satin_breaks_mm", &g.slice_lines)] {
                        if !lines.is_empty() {
                            let lines: Vec<Value> = lines
                                .iter()
                                .filter_map(|l| g.line(l))
                                .map(|l| json!(l.map(|q| [mm(q.x / 10.0), mm(q.y / 10.0)])))
                                .collect();
                            settings.insert(key.into(), Value::Array(lines));
                        }
                    }
                }
                if let Some((a, b)) = p.rails {
                    settings.insert("rails".into(), json!([a, b]));
                }
            }
            Kind::Run => {
                settings.insert("length_mm".into(), json!(p.run_len(&f)));
                settings.insert("repeats".into(), json!(p.run_repeats()));
            }
            Kind::Contour => {
                settings.insert("spacing_mm".into(), json!(p.contour_spacing()));
                settings.insert("length_mm".into(), json!(p.run_len(&f)));
                settings.insert("spiral".into(), json!(p.spiral == Some(true)));
                settings.insert("contour_follow".into(), json!(p.contour_follow().name()));
                if p.contour_follow() == crate::stitch::contour::Follow::Shape {
                    settings.insert("contour_rows".into(), json!(if p.contour_flexible() { "flexible" } else { "even" }));
                    if !p.contour_flexible() {
                        settings.insert("contour_corners".into(), json!(crate::design::contour_bends(s).name()));
                    }
                }
                if p.spiral == Some(true) {
                    settings.insert("contour_start".into(), json!(if p.contour_from_center() { "center" } else { "edge" }));
                } else {
                    settings.insert("contour_rings".into(), json!(p.contour_rings().name()));
                }
            }
            Kind::Blanket => {
                settings.insert(
                    "spacing_mm".into(),
                    json!(
                        p.spacing
                            .unwrap_or(crate::params::defaults::BLANKET_SPACING)
                    ),
                );
                settings.insert(
                    "width_mm".into(),
                    json!(p.width.unwrap_or(crate::params::defaults::BLANKET_WIDTH)),
                );
            }
            Kind::Couching => {
                settings.insert("spacing_mm".into(), json!(p.couching_spacing()));
                settings.insert("width_mm".into(), json!(p.couching_width()));
                if matches!(s.geometry, Geometry::Fill { .. }) {
                    // (As set_object takes it: false fills the shape with
                    // rows of yarn, true couches its outline.)
                    settings.insert("border".into(), json!(!p.couching_fills()));
                }
            }
            Kind::Applique => {
                settings.insert(
                    "width_mm".into(),
                    json!(p.width.unwrap_or(crate::params::defaults::APPLIQUE_WIDTH)),
                );
                let cover = p.applique_cover();
                settings.insert("applique_cover".into(), json!(cover.name()));
                settings.insert("applique_material".into(), json!(p.applique_material == Some(true)));
                settings.insert("applique_place_twice".into(), json!(p.applique_place_twice == Some(true)));
                if let Some(a) = ed.doc.arounds(&[i]).first() {
                    settings.insert("applique_distance_mm".into(), json!((a.by * 10.0).round() / 100.0));
                }
                if cover == crate::params::AppliqueCover::Satin {
                    settings.insert("spacing_mm".into(), json!(p.satin_spacing(&f)));
                    settings.insert(
                        "satin_position_pct".into(),
                        json!(p.applique_position_pct()),
                    );
                    let tack = p.applique_tack.unwrap_or_default();
                    settings.insert("applique_tack".into(), json!(tack.name()));
                } else {
                    let (width, spacing) = p.applique_prongs();
                    settings.insert("width_mm".into(), json!(width));
                    settings.insert("spacing_mm".into(), json!(spacing));
                }
                match p.step {
                    None => {
                        let mut steps = Vec::new();
                        if p.applique_material == Some(true) {
                            steps.extend(["cutting guide on the appliqué fabric", "stop: cut the piece out"]);
                        }
                        if p.applique_place_twice == Some(true) {
                            steps.push("placement line, sewn twice");
                        } else {
                            steps.push("placement line");
                        }
                        steps.push("stop: lay fabric");
                        if p.applique_tack().is_some() {
                            steps.extend(["tack-down", "stop: trim fabric"]);
                        }
                        steps.push(match cover {
                            crate::params::AppliqueCover::Satin => "satin cover",
                            crate::params::AppliqueCover::E => "E stitch cover",
                            crate::params::AppliqueCover::V => "V stitch cover",
                        });
                        settings.insert("steps".into(), json!(steps));
                    }
                    // (Broken apart: this object sews one step alone.)
                    Some(st) => {
                        let what = match st {
                            crate::params::AppliqueStep::Material => "cutting guide",
                            crate::params::AppliqueStep::Placement => "placement line",
                            crate::params::AppliqueStep::TackDown => "tack-down",
                            crate::params::AppliqueStep::Cover => "cover",
                        };
                        settings.insert("step".into(), json!(what));
                    }
                }
            }
            Kind::Meander => {
                settings.insert("spacing_mm".into(), json!(p.meander_spacing()));
            }
            Kind::Ripple => {
                settings.insert("ripple_rows".into(), json!(p.ripple_count()));
                settings.insert("ripple_reverse".into(), json!(p.ripple_reverse.unwrap_or(false)));
            }
            Kind::Cross => {
                settings.insert("cell_mm".into(), json!(p.cross_cell()));
            }
            Kind::Tartan => {
                settings.insert(
                    "sett".into(),
                    json!(
                        p.tartan_sett(s.color)
                            .iter()
                            .map(|(c, w)| json!({ "color": hex(*c), "width_mm": w }))
                            .collect::<Vec<_>>()
                    ),
                );
            }
            Kind::Motif => {
                settings.insert("length_mm".into(), json!(p.run_len(&f)));
            }
            Kind::Photo => {
                let o = crate::photo::FlashOptions::of(p);
                settings.insert("angle".into(), json!(o.angle));
                settings.insert("row_spacing_mm".into(), json!(o.spacing_mm));
                settings.insert("contrast".into(), json!(o.contrast));
                settings.insert("dark_fabric".into(), json!(o.dark_fabric));
                settings.insert("remove_background".into(), json!(o.remove_background));
                if o.remove_background {
                    settings.insert("background_tolerance".into(), json!(o.background_tolerance));
                }
            }
            Kind::Skip | Kind::Manual => {}
        }
        if matches!(kind, Kind::Fill | Kind::Motif) && p.motif.is_some() {
            settings.insert("motif".into(), json!(p.motif));
            if let Some((w, h)) = p.tile {
                settings.insert("tile_mm".into(), json!([w, h]));
            }
            settings.insert(
                "layout".into(),
                json!(p.layout.unwrap_or_default().name()),
            );
            if kind == Kind::Fill {
                settings.insert("pattern_only".into(), json!(p.pattern_only()));
            }
            let problems = crate::design::shape_motif(p)
                .map(|m| {
                    crate::stitch::motif::problems(
                        &m,
                        kind == Kind::Fill,
                        p.fill_angle().to_radians(),
                    )
                })
                .unwrap_or_else(|| vec!["The motif has no size.".to_string()]);
            settings.insert("motif_problems".into(), json!(problems));
        }
        if kind != Kind::Skip {
            for (k, v) in [("start", p.start), ("end", p.end)] {
                if let Some(t) = v {
                    settings.insert(k.into(), json!(t));
                }
            }
            if let Some(on) = p.trim_before {
                settings.insert("trim_before".into(), json!(on));
            }
            if let Some(j) = p.join {
                settings.insert("join".into(), json!(j.name()));
            }
            for (k, v) in [("trim", p.trim), ("stop", p.stop)] {
                if v == Some(true) {
                    settings.insert(k.into(), json!(true));
                }
            }
        }
        // (Said when they're so: hidden isn't sewn, locked can't be
        // selected on the canvas.)
        for (k, on) in [("hidden", p.hidden()), ("locked", p.locked())] {
            if on {
                settings.insert(k.into(), json!(true));
            }
        }
        let mut out = json!({
            "index": i,
            "name": ed.names.get(i),
            // (By its name; one nobody named, by its id, which tells it
            // from the others and names it to group_objects.)
            "group": ed.shown_group(i).map(|g| {
                if crate::svg::name_words(&g).is_empty() {
                    g
                } else {
                    ed.group_label(&g)
                }
            }),
            "kind": kind.name(),
            "allowed_kinds": allowed_kinds(s).iter().map(|k| k.name()).collect::<Vec<_>>(),
            // (A line can be filled, and then sewn as these too.)
            "kinds_once_filled": crate::editor::objects::kinds_once_filled(s).iter().map(|k| k.name()).collect::<Vec<_>>(),
            "lettering": ed.doc.lettering(i).map(|t| json!({ "text": t.text, "font": t.font, "size_mm": t.size_mm, "spacing_mm": t.spacing_mm, "arc_mm": t.arc_mm, "bold": t.bold, "italic": t.italic, "leading": t.leading, "align": t.align.name(), "h_scale": t.h_scale, "v_scale": t.v_scale, "case": t.case.name(), "on_path": t.path.is_some(), "path_offset": t.path_offset, "path_end": t.path_end, "path_flip": t.path_flip, "link": t.link.map_or("off", |l| if l.0 == crate::params::Link::Run { "run" } else { "jump" }), "link_mm": t.link.map(|l| l.1), "kern": t.kern.iter().map(|(k, v)| json!({ "at": k, "mm": v })).collect::<Vec<_>>() })),
            "prompt": ed.doc.prompt(i),
            "source": match (s.part, &s.geometry) { (Part::Stroke, _) => "stroke", (_, Geometry::Fill { .. }) => "filled shape", _ => "stroke" },
            "color": hex(s.color),
            "center_mm": [mm(b.center().x / 10.0), mm(b.center().y / 10.0)],
            "size_mm": [mm(b.width() / 10.0), mm(b.height() / 10.0)],
            "stitches": ed.design.per_shape.get(i).copied().unwrap_or(0),
            "settings": settings,
            "problems": ed.issues.iter().filter(|x| x.shape == Some(i)).map(|x| x.message.clone()).collect::<Vec<_>>(),
        });
        // (Its stitches edited one by one in the studio: said, so a change
        // that would make them again isn't made without knowing.)
        if ed.doc.trace_id(i).is_some() {
            out["live_trace"] = json!(true);
        }
        if ed.doc.edited_by_hand(i) && kind != Kind::Skip {
            out["stitches_edited_by_hand"] = json!(true);
        }
        // (Lettering in a BX font: its letters are stitches as digitized,
        // whatever its stitch type and settings say.)
        if ed.doc.lettering(i).is_some_and(|t| crate::formats::bx::is_stitch_font(&t.font)) {
            out["bx_font"] = json!("letters sewn as the font's digitizer stitched them: stitch type and settings don't change them");
        }
        // Where it starts and ends, when marked, as the points start and
        // end stand for.
        if kind != Kind::Skip {
            for (k, v) in [("start_mm", p.start), ("end_mm", p.end), ("contour_join_mm", p.join_at)] {
                if let Some(q) = v.and_then(|t| crate::design::outline_at(&s.geometry, t)) {
                    out[k] = json!([mm(q.x / 10.0), mm(q.y / 10.0)]);
                }
            }
            if p.kind == Some(Kind::Contour)
                && p.contour_follow() == crate::stitch::contour::Follow::Circle
                && let Some(q) = crate::design::contour_middle(s)
            {
                out["contour_center_mm"] = json!([mm(q.x / 10.0), mm(q.y / 10.0)]);
            }
        }
        out
    }

    /// `list_machines`: every machine, the document's and the one new
    /// documents start with.
    pub fn machines_json(&self, ed: &Editor) -> Value {
        let hoop = crate::document::format_hoop;
        json!({
            "machines": self.machines.all().map(|p| json!({
                "id": p.id,
                "brand": self.machines.brand_of(p),
                "name": p.name,
                "hoops": p.all_hoops().map(crate::machine::profile::hoop_id).collect::<Vec<_>>(),
                "default_hoop": hoop(p.default_hoop),
                "format": p.format,
                "min_stitch_mm": p.min_stitch_mm,
                "lock": p.lock.map(crate::machine::profile::lock_json),
                "link": p.link,
                "sewn_from_zigzag": p.tested,
                "source": p.source,
                "yours": self.machines.is_yours(&p.id),
                "made_by_you": self.machines.is_mine(&p.id),
            })).collect::<Vec<_>>(),
            "document": ed.doc.settings.machine,
            "new_documents": self.machines.current,
        })
    }

    /// The path and the object for Route Thread Along Path: an open line
    /// (the way, drawn with the pen or any line tool) selected with the
    /// object the thread is to be sewn to along it; or just the line, if
    /// it's the one Edit Thread Route made of an object's route.
    pub fn route_pair(&self, ed: &Editor) -> Option<(usize, usize)> {
        let sel = ed.sel_indices();
        let line = |i: usize| {
            ed.doc.lettering(i).is_none()
                && matches!(&ed.doc.shapes[i].geometry,
                    Geometry::Stroke { lines, .. } if lines.len() == 1 && !lines[0].1 && lines[0].0.len() >= 2)
        };
        let at = |uid: usize| ed.doc.shapes.iter().position(|s| s.uid == uid);
        match sel.as_slice() {
            &[a, b] => match (line(a), line(b)) {
                (true, false) => Some((a, b)),
                (false, true) => Some((b, a)),
                // (Two lines: the way is the one that isn't sewn, or else
                // the one drawn last.)
                (true, true) => {
                    let skip = |i: usize| ed.doc.shapes[i].params.kind == Some(Kind::Skip);
                    Some(if skip(a) && !skip(b) { (a, b) } else { (b, a) })
                }
                _ => None,
            },
            &[a] if line(a) => {
                let (guide, target) = self.route_edit?;
                (ed.doc.shapes[a].uid == guide)
                    .then(|| at(target))
                    .flatten()
                    .map(|t| (a, t))
            }
            _ => None,
        }
    }

    /// The drawing and the shapes for Use as Motif: of what's selected, the
    /// lines (or, with none, the smallest filled shape) are the motif and
    /// the filled shapes left are what it's used on.
    pub fn motif_pair(&self, ed: &Editor) -> Option<(usize, Vec<usize>)> {
        let sel = ed.sel_indices();
        if sel.len() < 2 || sel.iter().any(|&i| ed.doc.lettering(i).is_some()) {
            return None;
        }
        let stroke = |i: usize| matches!(ed.doc.shapes[i].geometry, Geometry::Stroke { .. });
        let lines: Vec<usize> = sel.iter().copied().filter(|&i| stroke(i)).collect();
        let source = match lines.as_slice() {
            [one] => *one,
            [] => *sel.iter().min_by(|&&a, &&b| {
                let area = |i: usize| {
                    let b = shape_bounds(&ed.doc.shapes[i]);
                    b.width() * b.height()
                };
                area(a).total_cmp(&area(b))
            })?,
            _ => return None,
        };
        let targets: Vec<usize> = sel
            .iter()
            .copied()
            .filter(|&i| i != source && !stroke(i))
            .collect();
        (!targets.is_empty()).then_some((source, targets))
    }

    /// Object › Use as Motif: the selected drawing becomes the motif of the
    /// selected shapes (a patterned fill on a fill, else a motif fill), and
    /// goes. One undo step.
    pub fn use_as_motif(&mut self, ed: &mut Editor) {
        let Some((source, targets)) = self.motif_pair(ed) else {
            self.status = crate::i18n::tr("Select a small drawing (a line) and the shapes to fill with it.").into();
            return;
        };
        let uids: Vec<usize> = targets.iter().map(|&i| ed.doc.shapes[i].uid).collect();
        let mut steps: Vec<Value> = targets
            .iter()
            .map(|&t| {
                let mut a = json!({ "object": t, "motif": source });
                if !matches!(
                    ed.doc.shapes[t].params.kind.unwrap_or(Kind::Fill),
                    Kind::Fill | Kind::Motif
                ) {
                    a["kind"] = json!("motif");
                }
                json!({ "tool": "set_object", "arguments": a })
            })
            .collect();
        steps.push(json!({ "tool": "delete_object", "arguments": { "object": source } }));
        let r = run_tool(&mut Core { ws: self, ed }, "batch", &json!({ "terse": true, "steps": steps }));
        if r.is_error {
            self.status = crate::tr!("Couldn't use it as a motif: {error}", error = text_of(&r));
            return;
        }
        let now: Vec<usize> = uids
            .iter()
            .filter_map(|u| ed.doc.shapes.iter().position(|s| s.uid == *u))
            .collect();
        ed.set_selection(&now);
        self.status = crate::i18n::tr("The drawing is the motif now: set its size and layout in the Stitch panel.").into();
    }

    /// Stitch › Route Thread Along Path: the selected line becomes the way
    /// the thread is sewn to the selected object (its `route_mm`), and
    /// goes. One undo step.
    pub fn route_along_selected(&mut self, ed: &mut Editor) {
        let Some((guide, target)) = self.route_pair(ed) else {
            self.status =
                crate::i18n::tr("Select the line to route along and the object the thread goes to.").into();
            return;
        };
        let Geometry::Stroke { lines, .. } = &ed.doc.shapes[guide].geometry else {
            return;
        };
        let mut way = lines[0].0.clone();
        // Towards the object: the end nearer it is where it arrives.
        let b = shape_bounds(&ed.doc.shapes[target]);
        if !b.is_empty() && way[0].dist(b.center()) < way[way.len() - 1].dist(b.center()) {
            way.reverse();
        }
        // No more points than say where it goes (a curve comes flattened
        // into many), and no more than a name holds.
        let mut tol = 1.5;
        let mut pts = simplified(&way, tol);
        while pts.len() > 40 {
            tol *= 1.6;
            pts = simplified(&way, tol);
        }
        let uid = ed.doc.shapes[target].uid;
        let name = ed.names[target].clone();
        let route: Vec<Value> = pts
            .iter()
            .map(|q| json!([q.x / 10.0, q.y / 10.0]))
            .collect();
        let r = run_tool(&mut Core { ws: self, ed }, 
            "batch",
            &json!({ "terse": true, "steps": [
                { "tool": "set_object", "arguments": { "object": target, "route_mm": route } },
                { "tool": "delete_object", "arguments": { "object": guide } },
            ] }),
        );
        if r.is_error {
            self.status = crate::tr!("Couldn't route it: {error}", error = text_of(&r));
            return;
        }
        self.route_edit = None;
        if let Some(i) = ed.doc.shapes.iter().position(|s| s.uid == uid) {
            ed.set_selection(&[i]);
        }
        self.status = crate::trn!(
            "The thread is sewn to {name} along that line ({n} point).",
            "The thread is sewn to {name} along that line ({n} points).",
            n = pts.len(),
            name = name
        );
    }

    /// Stitch › Edit Thread Route: the selected object's route as a line
    /// (green, not sewn) to reshape with the path tools; Route Thread
    /// Along Path puts it back.
    pub fn edit_route_as_path(&mut self, ed: &mut Editor) {
        let Some(target) = ed
            .sel_indices()
            .into_iter()
            .find(|&i| ed.doc.shapes[i].params.via.is_some())
        else {
            self.status = crate::i18n::tr("Select an object the thread is routed to.").into();
            return;
        };
        // As it's sewn (from where the thread was), or else as it's kept.
        let way: Vec<P> = ed.design
            .routes
            .iter()
            .find(|(i, _)| *i == target)
            .map(|(_, w)| w.clone())
            .or_else(|| {
                let via = ed.doc.shapes[target].params.via.as_ref()?;
                Some(
                    via.iter()
                        .map(|q| P::new(q.x * 10.0, q.y * 10.0))
                        .collect(),
                )
            })
            .unwrap_or_default();
        if way.len() < 2 {
            self.status = crate::i18n::tr(
                "That route is straight: draw a line for it and use Route Thread Along Path.",
            )
            .into();
            return;
        }
        // (With the curves it has, where it's sewn through its own points.)
        let path = vec![match &ed.doc.shapes[target].params.via {
            Some(via) if via.len() + 2 == way.len() => {
                crate::design::route_path(way[0], via, way[way.len() - 1])
            }
            _ => crate::bezier::SubPath {
                anchors: way
                    .iter()
                    .map(|&q| crate::bezier::Anchor::corner(q))
                    .collect(),
                closed: false,
            },
        }];
        let uid = ed.doc.shapes[target].uid;
        let mut idx = 0;
        match self.structural(ed, |d| {
            idx = d.add_drawing_path(&path, ROUTE_RGB, Kind::Skip)?;
            Ok(())
        }) {
            Ok(()) => {
                self.replan_soon(ed);
                self.route_edit = Some((ed.doc.shapes[idx].uid, uid));
                ed.set_selection(&[idx]);
                self.status =
                    crate::i18n::tr("Reshape the green line, then Stitch › Route Thread Along Path.").into();
            }
            Err(e) => self.status = crate::tr!("Couldn't make its line: {error}", error = format!("{e:#}")),
        }
    }

    /// Stitch › Clear Thread Route: the planner decides again.
    pub fn clear_routes(&mut self, ed: &mut Editor) {
        let idx: Vec<usize> = ed
            .sel_indices()
            .into_iter()
            .filter(|&i| ed.doc.shapes[i].params.via.is_some())
            .collect();
        if idx.is_empty() {
            return;
        }
        let r = run_tool(&mut Core { ws: self, ed }, "set_object", &json!({ "objects": idx, "route_mm": null }));
        self.status = if r.is_error {
            text_of(&r)
        } else {
            "Thread route cleared.".into()
        };
    }

    /// For a cut from `from` to `to` in `thread`, before object `target`:
    /// what a straight line between them lies on, stretch by stretch, and
    /// (`route`: between two objects, where a route can be given) the way
    /// that shows least.
    pub fn cut_ground(
        &self,
        ed: &Editor,
        target: usize,
        thread: [u8; 3],
        from: P,
        to: P,
        route: bool,
    ) -> (Value, Option<Value>) {
        use crate::design::{Backdrop, contrast, coverage};
        let d = &ed.design;
        // What's sewn before it, the last first.
        let place = d.sew_order.iter().position(|&i| i == target).unwrap_or(0);
        let before: Vec<usize> = d.sew_order[..place]
            .iter()
            .rev()
            .copied()
            .filter(|&i| {
                ed.doc
                    .shapes
                    .get(i)
                    .is_some_and(|s| !s.params.hidden() && s.params.kind != Some(Kind::Skip))
            })
            .collect();
        let mut names: Vec<usize> = Vec::new();
        let under: Vec<_> = before
            .iter()
            .filter_map(|&i| {
                let (rings, rule) = coverage(&ed.doc.shapes[i])?;
                names.push(i);
                Some((std::sync::Arc::new(crate::geom::Banded::new(&rings, rule)), ed.doc.shapes[i].color))
            })
            .collect();
        let ground = Backdrop {
            under: &under,
            // (Between two objects: none of the one it's coming to is sewn yet.)
            own: None,
            cloth: ed.doc.settings.cloth,
            thread,
        };
        // Straight across: runs of the same thing under it.
        let over = |q: P| -> (Option<usize>, [u8; 3]) {
            under
                .iter()
                .position(|(covers, _)| covers.inside(q))
                .map_or((None, ground.cloth), |k| (Some(names[k]), under[k].1))
        };
        let gap = from.dist(to);
        let n = (gap / 5.0).ceil().max(1.0) as usize;
        let mut runs: Vec<(Option<usize>, [u8; 3], f64)> = Vec::new();
        for k in 0..n {
            let (on, color) = over(from.lerp(to, (k as f64 + 0.5) / n as f64));
            match runs.last_mut() {
                Some(r) if r.0 == on => r.2 += gap / n as f64,
                _ => runs.push((on, color, gap / n as f64)),
            }
        }
        let crosses: Vec<Value> = runs
            .iter()
            .map(|&(on, color, len)| {
                json!({
                    "over": on.map_or("the cloth".to_string(), |i| ed.names.get(i).cloned().unwrap_or_default()),
                    "color": hex(color),
                    "mm": mm(len / 10.0),
                    "shows": mm(contrast(thread, color)),
                })
            })
            .collect();
        if !route {
            return (Value::Array(crosses), None);
        }
        // The way that shows least: each stretch counted for more the
        // plainer it would be (and not at all where it's as plain as can be).
        let reach = |w: f64| if w >= 0.98 { 0.0 } else { 1.0 - w };
        // (Straight across, unless some way round costs less than that.)
        let most = (gap * 1.6 + 60.0).min(600.0);
        let straight = ground
            .spends(&[from, to], &reach)
            .map(|c| (vec![from, to], c));
        let round = ground.least_seen(
            from,
            to,
            &reach,
            most,
            straight.as_ref().map_or(1e7, |s| s.1 * 0.97),
        );
        let way = round
            .or(straight)
            .map(|(line, spent)| {
                let len: f64 = line.windows(2).map(|w| w[0].dist(w[1])).sum();
                // (Its points between: where it leaves and arrives are the cut's own.)
                let inner = &line[1..line.len() - 1];
                json!({
                    "way_mm": inner.iter().map(|q| json!([mm(q.x / 10.0), mm(q.y / 10.0)])).collect::<Vec<_>>(),
                    "length_mm": mm(len / 10.0),
                    "needs_blend_mm": mm(spent / 10.0),
                    "straight": inner.is_empty(),
                })
            });
        (Value::Array(crosses), way)
    }

    /// `get_cuts`: where the thread is cut, and between what.
    pub fn cuts_json(&self, ed: &Editor) -> Value {
        let d = &ed.design;
        let at = |q: P| json!([mm(q.x / 10.0), mm(q.y / 10.0)]);
        let name = |i: usize| ed.names.get(i).cloned().unwrap_or_default();
        let mut cuts = Vec::new();
        for (b, block) in d.blocks.iter().enumerate() {
            for (r, run) in block.runs.iter().enumerate() {
                if !run.trim_before || r == 0 {
                    continue;
                }
                let (Some(&from), Some(&to)) = (block.runs[r - 1].pts.last(), run.pts.first())
                else {
                    continue;
                };
                // (Whose stitches end the run before, and begin this one.)
                let spans = |r: usize| d.stitch_shapes.get(b).and_then(|x| x.get(r));
                let after = spans(r - 1).and_then(|s| s.last()).map(|s| s.1);
                let before = spans(r).and_then(|s| s.first()).map(|s| s.1);
                let mut cut = json!({
                    "after": after.map(name),
                    "begins_on": before.map(name),
                    "same_object": after.is_some() && after == before,
                    "thread": hex(block.color),
                    "from_mm": at(from),
                    "to_mm": at(to),
                    "gap_mm": mm(from.dist(to) / 10.0),
                });
                // What the thread would lie on, sewn across: straight, and
                // by the way that shows least (for gaps worth the look).
                if let Some(target) = before.filter(|_| from.dist(to) <= 400.0) {
                    let (crosses, way) =
                        self.cut_ground(ed, target, block.color, from, to, after != before);
                    cut["straight_crosses"] = crosses;
                    if let Some(way) = way {
                        cut["least_seen_way"] = way;
                    }
                }
                cuts.push(cut);
            }
        }
        // How much of each way drawn by hand shows, as sewn now.
        let seen = crate::checks::route_seen(d, ed.doc.settings.cloth);
        json!({
            "cuts": cuts,
            "routed_by_hand": d.routes.iter().map(|(i, r)| {
                let mut way = json!({
                    "to": name(*i),
                    "way_mm": r.iter().map(|&q| at(q)).collect::<Vec<_>>(),
                });
                if let Some(t) = seen.iter().find(|t| t.shape == *i) {
                    way["sewn_mm"] = json!(mm(t.mm));
                    way["shows_mm"] = json!(mm(t.seen_mm));
                    way["on_cloth_mm"] = json!(mm(t.cloth_mm));
                }
                way
            }).collect::<Vec<_>>(),
            "blended_gaps": d.blends.iter().map(|w| json!({
                "way_mm": w.iter().map(|&q| at(q)).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
            "note": "A cut between two objects is saved by giving the one it begins on a route_mm; one inside an object (same_object) is the document's connect_mm, blend_mm or over_sewn to save. straight_crosses is what the thread would lie on sewn straight across (shows: 0 can't be seen, 1 as plain as it gets). least_seen_way is the way round that shows least: pass its way_mm as route_mm to take it, or set blend_mm to at least its needs_blend_mm for the planner to take it (and others like it) by itself. No least_seen_way: every way crosses something the thread stands out on, and the cut is better kept. routed_by_hand: each way drawn by hand as it's sewn now (sewn_mm, from where the object before ends to where this one begins), how much of it stands out against what it lies on (shows_mm: 2 or more is a problem, and check_design names it) and how much lies on bare cloth (on_cloth_mm). A way that shows: redraw it, or set its route_mm to null to cut there instead.",
        })
    }

    pub fn design_json(&self, ed: &Editor) -> Value {
        // The prompt each object was made for, once each: an object has
        // its place in `prompts`, not the words over again.
        let mut prompts: Vec<Value> = Vec::new();
        // (The effects kept live with outlines, read once for them all.)
        let effects: Vec<(usize, String)> = if ed.doc.has_effects() {
            let all: Vec<usize> = (0..ed.doc.shapes.len()).collect();
            ed.doc
                .effect_targets(&all)
                .into_iter()
                .filter_map(|t| Some((t.index, effect_words(&t.effect?))))
                .collect()
        } else {
            Vec::new()
        };
        let objects: Vec<Value> = (0..ed.doc.shapes.len())
            .map(|i| {
                let mut o = self.object_json(ed, i);
                // (An element's fill and its outline are one path.)
                let id = &ed.doc.shapes[i].id;
                if let Some((_, e)) = effects.iter().find(|(k, _)| ed.doc.shapes[*k].id == *id) {
                    o["effect"] = json!(e);
                }
                if let Some(p) = o.get("prompt").filter(|p| p.is_string()).cloned() {
                    let k = prompts.iter().position(|x| *x == p).unwrap_or_else(|| {
                        prompts.push(p);
                        prompts.len() - 1
                    });
                    o["prompt"] = json!(k);
                }
                o
            })
            .collect();
        let b = ed.design.bounds();
        let total = ed.design.stitch_count();
        let (hw, hh) = ed.doc.settings.hoop;
        let hoop = ed.doc.settings.hoop();
        let (hoop_shape, hoop_radius) = match hoop.shape {
            crate::hoop::HoopShape::Rect => ("rect", 0.0),
            crate::hoop::HoopShape::Rounded { radius } => ("rounded", radius),
            crate::hoop::HoopShape::Round => ("round", hoop.corner_radius()),
            crate::hoop::HoopShape::Oval => ("oval", 0.0),
        };
        let fabric = ed.doc.settings.fabric();
        let mut v = json!({
            "coordinates": "millimetres; origin = hoop center; +x right, +y down",
            "document": {
                "name": ed.doc.name,
                "file": (!self.window().remote_caller)
                    .then(|| ed.doc.path.as_ref().map(|p| p.display().to_string()))
                    .flatten(),
                "unsaved_changes": ed.modified,
                "selected": ed.selected_names(),
                "fabric": fabric.id,
                "fabric_name": fabric.name,
                "hoop": { "id": crate::machine::profile::hoop_id(hoop), "name": self.hoop_label(ed, false), "width_mm": hw, "height_mm": hh, "shape": hoop_shape, "corner_radius_mm": hoop_radius },
                "machine": ed.doc.settings.machine.as_ref().map(|id| json!({
                    "id": id,
                    "name": self.machine_label(ed),
                    "format": self.machine(ed).and_then(|p| p.format),
                })),
                "min_stitch_mm": ed.doc.settings.min_stitch_mm,
                // (The person's, for every design: set in Settings › Checks.)
                "check_limits_mm": ed.limits.to_json(),
                "lock": crate::machine::profile::lock_json(ed.doc.settings.lock),
                "remove_overlaps": ed.doc.settings.remove_overlaps,
                "connect_mm": ed.doc.settings.connect_mm,
                "blend_mm": ed.doc.settings.blend_mm,
                "over_sewn": ed.doc.settings.over_sewn,
                "hat_order": ed.doc.settings.hat_order,
                "group_colors": ed.doc.settings.group_colors,
                "preview_color": hex(ed.doc.settings.cloth),
                "preview_fabric": ed.doc.settings.cloth_look.map_or("none", |c| c.name()),
            },
            "stats": {
                "width_mm": mm(b.width() / 10.0),
                "height_mm": mm(b.height() / 10.0),
                "stitches": total,
                "colors": ed.design.blocks.len(),
                "trims": ed.design.trim_count(),
                "blended_gaps": ed.design.blends.len(),
                "minutes": (total as f64 / SPM).ceil(),
            },
            "objects": objects,
            "prompts": prompts,
            "design_problems": ed.issues.iter().filter(|x| x.shape.is_none()).map(|x| issue_json(x, &ed.names)).collect::<Vec<_>>(),
        });
        if ed.planner.failed {
            v["plan_failed"] = "The stitches couldn't be planned as the design is now: the stitch counts, stats and problems here are from before the last change. Undo it, or change the object and try again.".into();
        }
        // (The person's switch in the Agent panel, for an agent that isn't
        // the panel's and so isn't told with each message.)
        if self.window().teaching {
            v["teaching_mode"] = "on: the person wants to be shown how. Use teach to carry the steps out in the window instead of making the change with the editing tools.".into();
        }
        v
    }

    pub fn problems(&self, ed: &Editor) -> Problems {
        ed.issues.iter().map(|i| problem(ed, i)).collect()
    }

    /// Problems introduced since the snapshot, once the edit has been planned.
    pub fn new_problems(&self, ed: &Editor, before: &Problems) -> Vec<Value> {
        if !ed.plan_is_current() {
            return Vec::new();
        }
        ed.issues
            .iter()
            .filter(|i| !before.contains(&problem(ed, i)))
            .map(|i| issue_json(i, &ed.names))
            .collect()
    }

    pub fn report_new_problems(&self, ed: &Editor, out: &mut Value, before: &Problems) {
        if ed.planner.failed {
            if let Some(fields) = out.as_object_mut() {
                fields.remove("new_problems");
            }
            out["plan_failed"] = "The stitches couldn't be planned after this edit, so its problems aren't known. Undo it, or change the object and try again.".into();
        } else if ed.plan_is_current() {
            out["new_problems"] = Value::Array(self.new_problems(ed, before));
        }
    }

    /// A tool's result in a line: that it worked, what it added, and what
    /// it broke. (A result that's already a sentence stays as it is; inside
    /// a batch the stitches aren't planned yet, so the batch says what's new.)
    pub fn terse_result(&self, ed: &Editor, full: ToolResult, before: &Problems) -> ToolResult {
        let Ok(value @ Value::Object(_)) = serde_json::from_str::<Value>(&text_of(&full)) else {
            return full;
        };
        let mut out = json!({ "ok": true });
        let added = added_names(&value);
        if !added.is_empty() {
            out["added"] = Value::Array(added);
        }
        // What it costs to sew, when a tool says (trace_image): kept.
        for k in ["new_colors", "trims"] {
            if let Some(v) = value.get(k) {
                out[k] = v.clone();
            }
        }
        if !ed.batching {
            self.report_new_problems(ed, &mut out, before);
        }
        let mut r = ToolResult::json(&out);
        r.content.extend(
            full.content
                .into_iter()
                .filter(|c| matches!(c, Content::Image(_))),
        );
        r
    }

    /// Place a file; says so if it came with stitches missing.
    pub fn tool_place_file(&mut self, ed: &mut Editor, args: &Value) -> Result<ToolResult, String> {
        let path = match args.get("path").and_then(Value::as_str).map(PathBuf::from) {
            Some(p) if p.is_absolute() => p,
            _ => return Err("path must be absolute".into()),
        };
        let num = |k: &str| {
            args.get(k)
                .and_then(Value::as_f64)
                .filter(|v| v.is_finite())
        };
        let place = Placement {
            center_mm: Some((num("x_mm").unwrap_or(0.0), num("y_mm").unwrap_or(0.0))),
            ..Placement::default()
        };
        let mut added = Vec::new();
        self.structural(ed, |d| {
            added = d.place_file(&path, place)?;
            Ok(())
        })
        .map_err(|e| format!("couldn't place {}: {e:#}", path.display()))?;
        self.replan_soon(ed);
        self.fit_view();
        let shapes: Vec<_> = added.iter().map(|&i| ed.doc.shapes[i].clone()).collect();
        let b = crate::svg::shapes_bounds(&shapes);
        let group = shapes
            .first()
            .and_then(|s| s.groups.first())
            .map(|g| ed.group_label(g));
        let objs: Vec<Value> = added.iter().map(|&i| self.object_json(ed, i)).collect();
        let mut out = json!({
            "added": objs,
            "group": group,
            "width_mm": b.width().round() / 10.0,
            "height_mm": b.height().round() / 10.0,
            "fits_hoop": ed.doc.settings.hoop().holds(&crate::editor::tools::layout::reach(&shapes), 0.0, false),
            "total_objects": ed.doc.shapes.len(),
            "design_problems": ed.issues.iter().filter(|x| x.shape.is_none()).map(|x| issue_json(x, &ed.names)).collect::<Vec<_>>(),
        });
        if ed.doc.incomplete {
            out["warning"] = INCOMPLETE_FILE.into();
        }
        Ok(ToolResult::json(&out))
    }

    pub fn tool_trace_image(&mut self, ed: &mut Editor, args: &Value) -> Result<ToolResult, String> {
        let path = match args.get("path").and_then(Value::as_str).map(PathBuf::from) {
            Some(p) if p.is_absolute() => p,
            _ => return Err("path must be absolute".into()),
        };
        // (A picture, of a size a picture is: not a device, or a file that
        // would hold the window up while all of it is read.)
        const MOST: u64 = 64 << 20;
        let file = std::fs::File::open(&path)
            .map_err(|e| format!("couldn't read {}: {e}", path.display()))?;
        let meta = file
            .metadata()
            .map_err(|e| format!("couldn't read {}: {e}", path.display()))?;
        if !meta.is_file() {
            return Err(format!("{} isn't a file", path.display()));
        }
        if meta.len() > MOST {
            return Err(format!("{} is too big to trace (over 64 MB)", path.display()));
        }
        let mut bytes = Vec::with_capacity((meta.len() as usize).min(4 << 20));
        std::io::Read::read_to_end(&mut std::io::Read::take(file, MOST + 1), &mut bytes)
            .map_err(|e| format!("couldn't read {}: {e}", path.display()))?;
        if bytes.len() as u64 > MOST {
            return Err(format!("{} is too big to trace (over 64 MB)", path.display()));
        }
        let num = |k: &str| {
            args.get(k)
                .and_then(Value::as_f64)
                .filter(|v| v.is_finite())
        };
        let (hw, hh) = ed.doc.settings.hoop;
        let image = crate::trace::Image::decode(&bytes).map_err(|e| format!("{e:#}"))?;
        let (w, h) = image.size();
        let aspect = h as f64 / w.max(1) as f64;
        let mut o = crate::trace::TraceOptions {
            width_mm: num("width_mm").unwrap_or_else(|| (hw * 0.8).min(hh * 0.8 / aspect)),
            ..Default::default()
        };
        if let Some(n) = args.get("colors").and_then(Value::as_u64) {
            if !(2..=10).contains(&n) {
                return Err("colors must be 2–10 (or leave it out to find them)".into());
            }
            o.colors = n as u32;
        }
        if let Some(b) = args.get("remove_background").and_then(Value::as_bool) {
            o.remove_background = b;
        }
        if let Some(b) = args.get("lines").and_then(Value::as_bool) {
            o.lines = b;
        }
        if let Some(v) = num("line_width_mm") {
            o.line_width_mm = v.clamp(0.3, 5.0);
        }
        if let Some(v) = num("detail") {
            o.detail = v.clamp(0.0, 100.0);
        }
        if let Some(v) = num("speckle_mm") {
            o.speckle_mm = v.clamp(0.0, 10.0);
        }
        o.threads = match args.get("threads").and_then(Value::as_str) {
            None | Some("none") => Vec::new(),
            Some(id) => match crate::editor::threads::Brand::from_id(id) {
                Some(b) => crate::editor::threads::chart(b).into_iter().map(|t| t.0).collect(),
                None => {
                    return Err(format!(
                        "threads must be none or a thread chart ({}), not {id}",
                        crate::editor::threads::Brand::all()
                            .into_iter()
                            .map(|b| b.id())
                            .collect::<Vec<_>>()
                            .join(", ")
                    ));
                }
            },
        };
        o.palette = match args.get("palette") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::String(s)) if s == "design" => {
                ed.doc.threads().into_iter().map(|t| t.0).collect()
            }
            Some(Value::Array(a)) => a
                .iter()
                .map(|v| v.as_str().and_then(parse_hex))
                .collect::<Option<Vec<_>>>()
                .ok_or("palette colors must look like #rrggbb")?,
            Some(_) => return Err("palette must be \"design\" or a list of #rrggbb".into()),
        };
        if let Some(v) = num("palette_reach") {
            o.palette_reach = v.clamp(0.0, 100.0);
        }
        let palette = o.palette.clone();
        let threads_before: Vec<[u8; 3]> = ed.doc.threads().into_iter().map(|t| t.0).collect();
        // (The plan is up to date when a call begins.)
        let trims_before = ed.design.trim_count();
        let t = crate::trace::trace(&image, &o).map_err(|e| format!("{e:#}"))?;
        let replace = args
            .get("replace")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let place = Placement {
            center_mm: Some((num("x_mm").unwrap_or(0.0), num("y_mm").unwrap_or(0.0))),
            width_mm: None,
            height_mm: None,
        };
        let mut added = Vec::new();
        self.structural(ed, |d| {
            if replace {
                // A new document for the same job: its fabric, hoop,
                // machine and the rest stay.
                empty_for_the_same_job(d);
            }
            added = d.add_svg(&t.svg, place)?;
            Ok(())
        })
        .map_err(|e| format!("{e:#}"))?;
        if replace {
            ed.selected = None;
        }
        self.replan_soon(ed);
        self.fit_view();
        // What it costs to sew: the threads it brought that weren't there,
        // and the trims (each separate piece of a color is a jump).
        // (Planned just above, unless a batch plans at its end: then now,
        // for the trims to be the trace's.)
        if ed.batching {
            self.replan(ed);
        }
        let new_colors: Vec<String> = t
            .colors
            .iter()
            .filter(|c| !threads_before.contains(c) && !palette.contains(c))
            .map(|&c| hex(c))
            .collect();
        let objs: Vec<Value> = added.iter().map(|&i| self.object_json(ed, i)).collect();
        Ok(ToolResult::json(&json!({
            "traced_as": t.method,
            "colors": t.colors.iter().map(|&c| hex(c)).collect::<Vec<_>>(),
            "new_colors": new_colors,
            "trims": { "before": trims_before, "after": ed.design.trim_count() },
            "added": objs,
            "total_objects": ed.doc.shapes.len(),
        })))
    }

    pub fn tool_simplify(&mut self, ed: &mut Editor, args: &Value) -> Result<ToolResult, String> {
        use crate::pathtools;
        let idx = self.resolve_many(ed, args.get("objects"))?;
        let level = match args.get("level") {
            None | Some(Value::Null) => {
                let mut b = crate::geom::Bounds::empty();
                for &i in &idx {
                    if let Ok(p) = ed.doc.edit_path(i) {
                        let pb = crate::bezier::bounds(&p);
                        if !pb.is_empty() {
                            b.add(pb.min);
                            b.add(pb.max);
                        }
                    }
                }
                let size = if b.is_empty() {
                    0.0
                } else {
                    b.width().max(b.height())
                };
                pathtools::auto_simplify_level(size / pathtools::PT)
            }
            Some(v) => v
                .as_f64()
                .filter(|l| (0.0..=100.0).contains(l))
                .ok_or("level must be a number from 0 to 100")?,
        };
        let tol = pathtools::simplify_level_tolerance(level) * pathtools::PT;
        let mut removed = 0;
        let (redo, cleared) = self.structural_keeping_redo(ed, |d| {
            removed = d.simplify_paths(&idx, tol)?;
            Ok(())
        })?;
        if removed == 0 {
            ed.undo.pop();
            ed.redo = redo;
            ed.redo_cleared = cleared;
            return Ok(ToolResult::text(format!(
                "Already as simple as level {level:.0} gets."
            )));
        }
        self.replan_soon(ed);
        Ok(ToolResult::text(format!(
            "Simplified at level {level:.0}: {removed} fewer points."
        )))
    }

    pub fn tool_clean_up(&mut self, ed: &mut Editor, args: &Value) -> Result<ToolResult, String> {
        let flag = |k: &str| args.get(k).and_then(Value::as_bool).unwrap_or(true);
        let tiny = args.get("tiny_mm").and_then(Value::as_f64).unwrap_or(1.0);
        if !(tiny.is_finite() && tiny > 0.0) {
            return Err("tiny_mm must be a positive number".into());
        }
        let opt = crate::document::CleanUp {
            stray: flag("stray_points"),
            specks: flag("tiny_objects"),
            speck: tiny.min(100.0) * 10.0,
            points: flag("extra_points"),
        };
        let dry = args
            .get("dry_run")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if dry {
            let mut doc = ed.doc.clone();
            let r = doc.clean_up(&opt, true).map_err(|e| format!("{e:#}"))?;
            return Ok(ToolResult::text(
                crate::editor::tools::path_tools::cleanup_summary(&r).replacen("Removed", "Would remove", 1),
            ));
        }
        let mut r = crate::document::CleanUpReport::default();
        let (redo, cleared) = self.structural_keeping_redo(ed, |d| {
            r = d.clean_up(&opt, false)?;
            Ok(())
        })?;
        if r.total() == 0 {
            ed.undo.pop();
            ed.redo = redo;
            ed.redo_cleared = cleared;
        } else {
            self.replan_soon(ed);
        }
        Ok(ToolResult::text(crate::editor::tools::path_tools::cleanup_summary(&r)))
    }

    pub fn tool_simplify_design(&mut self, ed: &mut Editor, args: &Value) -> Result<ToolResult, String> {
        use crate::editor::objects::Figures;
        use crate::document::SimplifyDesign;
        let threads = match args.get("threads") {
            None | Some(Value::Null) => None,
            Some(v) => Some(
                v.as_u64()
                    .filter(|&n| n >= 1)
                    .ok_or("`threads` must be a whole number, 1 or more")? as usize,
            ),
        };
        let mm = |key: &str, most: f64| match args.get(key) {
            None | Some(Value::Null) => Ok(0.0),
            Some(v) => v
                .as_f64()
                .filter(|m| m.is_finite() && (0.0..=most).contains(m))
                .ok_or(format!("`{key}` must be a number from 0 to {most}")),
        };
        let flag = |key: &str, default: bool| match args.get(key) {
            None | Some(Value::Null) => Ok(default),
            Some(v) => v.as_bool().ok_or(format!("`{key}` must be true or false")),
        };
        let opt = SimplifyDesign {
            threads,
            min_size_mm: mm("min_size_mm", SimplifyDesign::MAX_SIZE_MM)?,
            connect_mm: mm("connect_mm", SimplifyDesign::MAX_CONNECT_MM)?,
            group: flag("group_colors", true)?,
            unite: match args.get("unite") {
                None | Some(Value::Null) => crate::document::Unite::Off,
                Some(v) => v
                    .as_str()
                    .and_then(crate::document::Unite::by_id)
                    .ok_or("`unite` must be \"off\", \"similar\" or \"all\"")?,
            },
        };
        let dry = flag("dry_run", false)?;
        if ed.doc.shapes.is_empty() {
            return Err("there is nothing in the design to simplify".into());
        }
        if self.dirty_needs_plan(ed) {
            self.replan(ed);
        }
        let before = Figures::of(&ed.design);
        let (report, after) = if dry {
            let mut doc = ed.doc.clone();
            let r = doc.simplify_design(&opt).map_err(|e| format!("{e:#}"))?;
            (r, Figures::of(&doc.plan()))
        } else {
            let mut r = crate::document::SimplifyReport::default();
            let (redo, cleared) = self.structural_keeping_redo(ed, |d| {
                r = d.simplify_design(&opt)?;
                Ok(())
            })?;
            if r.changed() {
                self.replan(ed);
            } else {
                // Nothing to undo.
                ed.undo.pop();
                ed.redo = redo;
                ed.redo_cleared = cleared;
            }
            (r, Figures::of(&ed.design))
        };
        let figures = |f: &Figures| {
            json!({
                "threads": f.threads,
                "thread_changes": f.changes,
                "trims": f.trims,
                "stitches": f.stitches,
                "minutes": f.minutes,
            })
        };
        let hex = |c: [u8; 3]| format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]);
        Ok(ToolResult::json(&json!({
            "changed": report.changed() && !dry,
            "dry_run": dry,
            "before": figures(&before),
            "after": figures(&after),
            "merged_threads": report
                .merged
                .iter()
                .map(|(from, into)| json!({ "from": hex(*from), "into": hex(*into) }))
                .collect::<Vec<_>>(),
            "removed_objects": report.removed,
            "united_objects": report.united,
            "reordered": report.reordered,
            "connect_mm": report.connect_mm.1,
        })))
    }

    pub fn tool_add_outline(&mut self, ed: &mut Editor, args: &Value) -> Result<ToolResult, String> {
        let idx = self.resolve_many(ed, args.get("objects"))?;
        let width = args
            .get("width_mm")
            .and_then(Value::as_f64)
            .unwrap_or(crate::params::defaults::OUTLINE_SATIN_WIDTH);
        if !(width.is_finite() && width > 0.0) {
            return Err("width_mm must be a positive number".into());
        }
        let color = match args.get("color") {
            None | Some(Value::Null) => None,
            Some(v) => Some(
                v.as_str()
                    .and_then(parse_hex)
                    .ok_or("color must look like #rrggbb")?,
            ),
        };
        let kind = match args.get("kind").and_then(Value::as_str) {
            None | Some("run") => Kind::Run,
            Some("satin") => Kind::Satin,
            Some(k) => return Err(format!("kind must be run or satin, not {k}")),
        };
        let mut new = Vec::new();
        self.structural(ed, |d| {
            new = d.add_outline(&idx, kind, width, color)?;
            Ok(())
        })
        .map_err(|e| format!("{e:#}"))?;
        self.replan_soon(ed);
        ed.set_selection(&new);
        Ok(ToolResult::json(
            &json!({ "added": new.iter().map(|&i| self.object_json(ed, i)).collect::<Vec<_>>() }),
        ))
    }

    pub fn tool_break_into_columns(&mut self, ed: &mut Editor, args: &Value) -> Result<ToolResult, String> {
        let idx = self.resolve_many(ed, args.get("objects"))?;
        let mut new = Vec::new();
        self.structural(ed, |d| {
            new = d.break_into_columns(&idx)?;
            Ok(())
        })
        .map_err(|e| format!("{e:#}"))?;
        self.replan_soon(ed);
        ed.set_selection(&new);
        Ok(ToolResult::json(
            &json!({ "made": new.iter().map(|&i| self.object_json(ed, i)).collect::<Vec<_>>() }),
        ))
    }

    /// `convert_trace`: live traces made ordinary objects.
    pub fn tool_convert_trace(&mut self, ed: &mut Editor, args: &Value) -> Result<ToolResult, String> {
        let idx = self.resolve_many(ed, args.get("objects").or_else(|| args.get("object")))?;
        let mut ids: Vec<String> = Vec::new();
        for &i in &idx {
            let id = ed.doc.trace_id(i).ok_or_else(|| format!("{} isn't part of a live trace", ed.names[i]))?;
            if !ids.iter().any(|x| x == id) {
                ids.push(id.to_string());
            }
        }
        let mut uids = Vec::new();
        self.structural(ed, |d| {
            for id in &ids {
                let made = d.convert_trace(id)?;
                uids.extend(made.iter().map(|&i| d.shapes[i].uid));
            }
            Ok(())
        })
        .map_err(|e| format!("{e:#}"))?;
        self.replan_soon(ed);
        let made: Vec<usize> = (0..ed.doc.shapes.len()).filter(|&i| uids.contains(&ed.doc.shapes[i].uid)).collect();
        ed.set_selection(&made);
        Ok(ToolResult::json(
            &json!({ "made": made.iter().map(|&i| self.object_json(ed, i)).collect::<Vec<_>>() }),
        ))
    }

    pub fn tool_break_apart_applique(&mut self, ed: &mut Editor, args: &Value) -> Result<ToolResult, String> {
        let idx = self.resolve_many(ed, args.get("objects"))?;
        let flag = |k: &str| args.get(k).and_then(Value::as_bool).unwrap_or(false);
        let sewn = match (flag("together"), flag("one_piece_at_a_time")) {
            (false, _) => crate::document::Sewn::Apart,
            (true, false) => crate::document::Sewn::Together,
            (true, true) => crate::document::Sewn::EachPiece,
        };
        let mut new = Vec::new();
        self.structural(ed, |d| {
            new = d.break_apart_applique(&idx, sewn)?;
            Ok(())
        })
        .map_err(|e| format!("{e:#}"))?;
        self.replan_soon(ed);
        ed.set_selection(&new);
        Ok(ToolResult::json(
            &json!({ "made": new.iter().map(|&i| self.object_json(ed, i)).collect::<Vec<_>>() }),
        ))
    }

    pub fn tool_add_applique_around(&mut self, ed: &mut Editor, args: &Value) -> Result<ToolResult, String> {
        let idx = self.resolve_many(ed, args.get("objects"))?;
        let mm = around_mm(args, "distance_mm")?.unwrap_or(super::around::USUAL_MM);
        let mut new = 0;
        self.structural(ed, |d| {
            new = d.add_applique_around(&idx, mm * 10.0)?;
            Ok(())
        })
        .map_err(|e| format!("{e:#}"))?;
        self.replan_soon(ed);
        ed.set_selection(&[new]);
        Ok(ToolResult::json(&json!({ "made": self.object_json(ed, new) })))
    }

    pub fn tool_measure_stitching(&mut self, ed: &mut Editor, args: &Value) -> Result<ToolResult, String> {
        use crate::design::measure;
        let satin = |s: &crate::svg::Shape| {
            s.stitches.is_none()
                && s.params.kind == Some(Kind::Satin)
                && match &s.geometry {
                    Geometry::Fill { .. } => !s.params.is_border() && !s.outline,
                    Geometry::Stroke { .. } => measure::drawn_column(s).is_some(),
                }
        };
        let asked: Vec<usize> = match args.get("objects") {
            None | Some(Value::Null) => (0..ed.doc.shapes.len())
                .filter(|&i| satin(&ed.doc.shapes[i]))
                .collect(),
            some => self.resolve_many(ed, some)?,
        };
        // What this can't measure (a border satin, a fill, a run) is said
        // and left out, not a failure of the rest.
        let (idx, skipped): (Vec<usize>, Vec<usize>) =
            asked.into_iter().partition(|&i| satin(&ed.doc.shapes[i]));
        if idx.is_empty() {
            return Err(if skipped.is_empty() {
                "there's no satin to measure: a filled shape sewn in satin, or a two-rail satin"
                    .into()
            } else {
                "none of these is a satin column or a filled shape sewn in satin (a border satin, a fill or a run isn't measured this way: see review_design and check_design)".into()
            });
        }
        let within = match args.get("within") {
            None | Some(Value::Null) => Vec::new(),
            some => self.resolve_many(ed, some)?,
        };
        if let Some(&i) = within
            .iter()
            .find(|&&i| !matches!(ed.doc.shapes[i].geometry, Geometry::Fill { .. }))
        {
            return Err(format!(
                "`within`: object {i} isn't a filled shape, so it has no outline to hold stitching to"
            ));
        }
        let take = |idx: &[usize]| -> Vec<crate::svg::Shape> {
            idx.iter().map(|&i| ed.doc.shapes[i].clone()).collect()
        };
        let (shapes, held) = (take(&idx), take(&within));
        let opt = ed.doc.plan_options();
        let (outline, bare) = measure::counted(&shapes, &held);
        let l =
            crate::design::caught(|| measure::measured(&shapes, &held, &opt)).map_err(|_| {
                "those objects couldn't be measured (an internal error on their outlines)"
                    .to_string()
            })?;
        let mm2 = |cells: usize| mm(cells as f64 / 100.0);
        let measures = json!({
            "trims": l.trims,
            "trims_needed": l.owed,
            "travel_showing": l.exposed,
            "stitches_outside": outline.then_some(l.outside),
            "stitches_leaving_shape": l.astray,
            "bare_mm2": bare.then(|| mm2(l.bare)),
            "crowded_needle_points": l.crowded,
            "seams": l.seams,
            "piled_mm2": mm2(l.layers),
            "stitches_off_square": l.skewed,
            "stitches_off_edge": l.off_edge,
            "worst_lean_deg": l.lean,
            "pointed_ends": l.pointed,
            "filled_parts": l.fills,
        });
        // (What isn't a fault at nothing: the cuts it can't do without.)
        let amount = |key: &str, v: &Value| -> Option<f64> {
            let x = v.get(key)?.as_f64()?;
            Some(match key {
                "trims" => {
                    (x - v.get("trims_needed").and_then(Value::as_f64).unwrap_or(0.0)).max(0.0)
                }
                _ => x,
            })
        };
        let keys: Vec<&str> = measures
            .as_object()
            .map(|m| {
                m.keys()
                    .map(String::as_str)
                    .filter(|k| *k != "trims_needed")
                    .collect()
            })
            .unwrap_or_default();
        let faults: Vec<&str> = keys
            .iter()
            .copied()
            .filter(|k| amount(k, &measures).is_some_and(|x| x > 0.0))
            .collect();
        let mut out = json!({
            "objects": idx,
            "columns": l.columns,
            "measures": measures,
            "faults": faults,
        });
        if !skipped.is_empty() {
            out["not_measured"] = json!({
                "objects": skipped.iter().map(|&i| ed.names.get(i).cloned().unwrap_or_default()).collect::<Vec<_>>(),
                "why": "not a satin column or a filled shape sewn in satin (a border satin, a fill or a run): review_design and check_design look over those",
            });
        }
        if !outline {
            out["note"] = json!(
                "No outline to hold these columns to: stitches_outside and bare_mm2 aren't measured. Pass the shape they came from (an unsewn copy) as `within`."
            );
        } else if !bare {
            out["note"] = json!(
                "Too big an area to look over for bare cloth: bare_mm2 isn't measured. Measure fewer objects at a time."
            );
        }
        if let Some(before) = args.get("before").filter(|b| b.is_object()) {
            let (mut better, mut worse) = (Vec::new(), Vec::new());
            let mut changes = serde_json::Map::new();
            for k in &keys {
                let (Some(was), Some(now)) = (amount(k, before), amount(k, &out["measures"]))
                else {
                    continue;
                };
                if (now - was).abs() > 1e-9 {
                    changes.insert(
                        (*k).into(),
                        json!({ "before": before[*k], "after": out["measures"][*k] }),
                    );
                    if now < was {
                        better.push(*k)
                    } else {
                        worse.push(*k)
                    }
                }
            }
            out["compared"] = json!({
                "verdict": match (better.is_empty(), worse.is_empty()) {
                    (true, true) => "same",
                    (false, true) => "better",
                    (true, false) => "worse",
                    (false, false) => "mixed",
                },
                "better": better,
                "worse": worse,
                "changes": changes,
            });
        }
        Ok(ToolResult::json(&out))
    }

    pub fn tool_create_outlines(&mut self, ed: &mut Editor, args: &Value) -> Result<ToolResult, String> {
        let idx = self.resolve_many(ed, args.get("objects"))?;
        if let Some(&i) = idx.iter().find(|&&i| ed.doc.lettering(i).is_none()) {
            return Err(format!(
                "object {i} isn't text: only text is made outlines (a shape already is its outline)"
            ));
        }
        let uids: Vec<usize> = idx.iter().map(|&i| ed.doc.shapes[i].uid).collect();
        let mut new = Vec::new();
        self.structural(ed, |d| {
            for uid in &uids {
                let Some(i) = d.shapes.iter().position(|s| s.uid == *uid) else {
                    continue;
                };
                let j = d.expand_lettering(i)?;
                new.push(d.shapes[j].uid);
            }
            Ok(())
        })
        .map_err(|e| format!("{e:#}"))?;
        self.replan_soon(ed);
        let made: Vec<usize> = (0..ed.doc.shapes.len())
            .filter(|&i| new.contains(&ed.doc.shapes[i].uid))
            .collect();
        ed.set_selection(&made);
        Ok(ToolResult::json(
            &json!({ "made": made.iter().map(|&i| self.object_json(ed, i)).collect::<Vec<_>>() }),
        ))
    }

    /// Object `i`'s outline as `get_path` gives it.
    pub fn path_json(&self, ed: &Editor, i: usize, path: &crate::bezier::BezPath) -> Value {
        let s = &ed.doc.shapes[i];
        let at = |p: crate::geom::P| json!([mm(p.x / 10.0), mm(p.y / 10.0)]);
        // (Which subpaths are a two-rail satin's rails: as it says, or as
        // they're told apart when it doesn't.)
        let rails: Option<(usize, usize)> = match &s.geometry {
            Geometry::Stroke { lines, .. }
                if s.params.kind == Some(Kind::Satin) && s.can_pair_rails() && lines.len() >= 2 =>
            {
                crate::stitch::satin::rails_of_subpaths(lines, s.params.satin_rails())
            }
            _ => None,
        };
        let subpaths: Vec<Value> = path
            .iter()
            .enumerate()
            .map(|(k, sp)| {
                let points: Vec<Value> = sp
                    .anchors
                    .iter()
                    .enumerate()
                    .map(|(n, a)| {
                        let mut point = serde_json::Map::new();
                        point.insert("point".into(), json!(n + 1));
                        point.insert("at_mm".into(), at(a.p));
                        if a.h_in != a.p {
                            point.insert("handle_in_mm".into(), at(a.h_in));
                        }
                        if a.h_out != a.p {
                            point.insert("handle_out_mm".into(), at(a.h_out));
                        }
                        Value::Object(point)
                    })
                    .collect();
                let mut sub = serde_json::Map::new();
                sub.insert("subpath".into(), json!(k + 1));
                sub.insert("closed".into(), json!(sp.closed));
                if let Some((a, b)) = rails
                    && path.len() == rails_count(s)
                {
                    sub.insert(
                        "role".into(),
                        json!(if k == a || k == b { "rail" } else { "rung" }),
                    );
                }
                sub.insert("points".into(), json!(points));
                Value::Object(sub)
            })
            .collect();
        json!({ "object": i, "name": ed.names.get(i), "subpaths": subpaths })
    }

    pub fn tool_get_path(&mut self, ed: &mut Editor, args: &Value) -> Result<ToolResult, String> {
        let i = self.resolve(ed, args.get("object"))?;
        if ed.doc.lettering(i).is_some() {
            return Err(
                "that object is text: its letters are edited as text (edit_text), or made outlines first (create_outlines)"
                    .into(),
            );
        }
        let path = ed.doc.edit_path(i).map_err(|e| format!("{e:#}"))?;
        Ok(ToolResult::json(&self.path_json(ed, i, &path)))
    }

    pub fn tool_edit_path(&mut self, ed: &mut Editor, args: &Value) -> Result<ToolResult, String> {
        use crate::bezier::{Anchor, SubPath};
        use crate::geom::P;
        let i = self.resolve(ed, args.get("object"))?;
        if ed.doc.lettering(i).is_some() {
            return Err(
                "that object is text: make it outlines first (create_outlines), then edit its points"
                    .into(),
            );
        }
        let edits = args
            .get("edits")
            .and_then(Value::as_array)
            .filter(|e| !e.is_empty())
            .ok_or("`edits` must be a list of one or more edits")?;
        let mut path = ed.doc.edit_path(i).map_err(|e| format!("{e:#}"))?;
        // (A satin's marked rails, kept right as subpaths come and go.)
        let mut rails = ed.doc.shapes[i].params.rails;
        let point = |v: Option<&Value>, what: &str| -> Result<P, String> {
            let xy = v
                .and_then(Value::as_array)
                .filter(|a| a.len() == 2)
                .and_then(|a| Some((a[0].as_f64()?, a[1].as_f64()?)))
                .filter(|(x, y)| x.is_finite() && y.is_finite())
                .ok_or(format!("`{what}` must be [x, y] in mm"))?;
            Ok(P::new(xy.0 * 10.0, xy.1 * 10.0))
        };
        for (n, e) in edits.iter().enumerate() {
            let said = |why: String| format!("edit {}: {why}", n + 1);
            let op = e.get("op").and_then(Value::as_str).ok_or_else(|| {
                said("`op` must be move, handles, insert, delete, add_subpath or delete_subpath".into())
            })?;
            // (Counted from 1; here from 0.)
            let number = |key: &str, most: usize, of: &str| -> Result<usize, String> {
                e.get(key)
                    .and_then(Value::as_u64)
                    .map(|k| k as usize)
                    .filter(|k| (1..=most).contains(k))
                    .map(|k| k - 1)
                    .ok_or_else(|| {
                        said(format!("`{key}` must be a number from 1 to {most} ({of})"))
                    })
            };
            if op == "add_subpath" {
                let pts = e
                    .get("points_mm")
                    .and_then(Value::as_array)
                    .filter(|a| a.len() >= 2)
                    .ok_or_else(|| said("`points_mm` must be two or more [x, y] points".into()))?;
                let anchors = pts
                    .iter()
                    .map(|v| point(Some(v), "points_mm").map(Anchor::corner))
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(said)?;
                let closed = e.get("closed").and_then(Value::as_bool).unwrap_or(false);
                path.push(SubPath { anchors, closed });
                continue;
            }
            // (Left out, with only one subpath to mean: that one.)
            let s = match (e.get("subpath"), path.len()) {
                (None | Some(Value::Null), 1) => 0,
                (None | Some(Value::Null), n) => {
                    return Err(said(format!(
                        "this object has {n} subpaths: say which with `subpath` (from 1; get_path lists them)"
                    )));
                }
                _ => number("subpath", path.len(), "this object's subpaths")?,
            };
            match op {
                "delete_subpath" => {
                    if let Some((a, b)) = rails {
                        let k = s as u32 + 1;
                        if k == a || k == b {
                            return Err(said(format!(
                                "subpath {k} is one of the satin's rails: a column needs both (delete the object to remove the column)"
                            )));
                        }
                        let down = |r: u32| if r > k { r - 1 } else { r };
                        rails = Some((down(a), down(b)));
                    }
                    if path.len() == 1 {
                        return Err(said(
                            "that's the object's only subpath: delete the object instead (delete_object)".into(),
                        ));
                    }
                    path.remove(s);
                }
                "move" => {
                    let k = number("point", path[s].anchors.len(), "that subpath's points")?;
                    let a = &mut path[s].anchors[k];
                    let by = match (e.get("to_mm"), e.get("by_mm")) {
                        (Some(to), None) => point(Some(to), "to_mm").map_err(said)? - a.p,
                        (None, Some(by)) => point(Some(by), "by_mm").map_err(said)?,
                        _ => return Err(said("give `to_mm` or `by_mm` (one of them)".into())),
                    };
                    (a.p, a.h_in, a.h_out) = (a.p + by, a.h_in + by, a.h_out + by);
                }
                "handles" => {
                    let k = number("point", path[s].anchors.len(), "that subpath's points")?;
                    let a = &mut path[s].anchors[k];
                    // (Null: no handle on that side. Left out: as it is.)
                    let mut given = false;
                    for (key, h) in [("in_mm", &mut a.h_in), ("out_mm", &mut a.h_out)] {
                        match e.get(key) {
                            None => continue,
                            Some(Value::Null) => *h = a.p,
                            at => *h = point(at, key).map_err(said)?,
                        }
                        given = true;
                    }
                    if !given {
                        return Err(said("give `in_mm`, `out_mm` or both".into()));
                    }
                }
                "delete" => {
                    let k = number("point", path[s].anchors.len(), "that subpath's points")?;
                    let least = if path[s].closed { 3 } else { 2 };
                    if path[s].anchors.len() <= least {
                        return Err(said(format!(
                            "subpath {} has only {} points: delete the subpath instead (delete_subpath)",
                            s + 1,
                            path[s].anchors.len()
                        )));
                    }
                    path[s].anchors.remove(k);
                }
                "insert" => {
                    let count = path[s].anchors.len();
                    let least = if path[s].closed { 1 } else { 2 };
                    if count < least {
                        return Err(said(format!(
                            "subpath {} has too few points ({count}) to insert on a segment",
                            s + 1
                        )));
                    }
                    let last = if path[s].closed { count } else { count - 1 };
                    let after = number(
                        "after",
                        last,
                        "the point the new one comes after; the last point only on a closed subpath",
                    )?;
                    let t = match e.get("t") {
                        None | Some(Value::Null) => 0.5,
                        Some(_) if e.get("at_mm").is_some_and(|v| !v.is_null()) => {
                            return Err(said("give `t` or `at_mm`, not both".into()));
                        }
                        Some(t) => t
                            .as_f64()
                            .filter(|t| *t > 0.0 && *t < 1.0)
                            .ok_or_else(|| said("`t` must be between 0 and 1".into()))?,
                    };
                    let (_, k) = crate::bezier::split(&mut path, s, after, t);
                    if let Some(at) = e.get("at_mm") {
                        // (Put there as a corner: the curve either side
                        // keeps its far handles.)
                        let at = point(Some(at), "at_mm").map_err(said)?;
                        path[s].anchors[k] = Anchor::corner(at);
                    }
                }
                other => {
                    return Err(said(format!(
                        "no op `{other}`: move, handles, insert, delete, add_subpath or delete_subpath"
                    )));
                }
            }
        }
        let uid = ed.doc.shapes[i].uid;
        self.structural(ed, |d| {
            d.set_path(i, &path)?;
            if let Some(j) = d.shapes.iter().position(|s| s.uid == uid)
                && d.shapes[j].params.rails != rails
            {
                d.shapes[j].params.rails = rails;
            }
            Ok(())
        })
        .map_err(|e| format!("{e:#}"))?;
        self.replan_soon(ed);
        let i = ed.doc
            .shapes
            .iter()
            .position(|s| s.uid == uid)
            .ok_or("the object has no outline left")?;
        let now = ed.doc.edit_path(i).map_err(|e| format!("{e:#}"))?;
        let mut out = self.path_json(ed, i, &now);
        out["settings"] = self.object_json(ed, i)["settings"].clone();
        Ok(ToolResult::json(&out))
    }

    /// `narrow_to_satin`: filled strokes drawn in to what one satin
    /// stitch sews.
    pub fn tool_narrow_to_satin(&mut self, ed: &mut Editor, args: &Value) -> Result<ToolResult, String> {
        let idx = self.resolve_many(ed, args.get("objects"))?;
        let uids: Vec<usize> = idx.iter().map(|&i| ed.doc.shapes[i].uid).collect();
        let mut n = 0;
        self.structural(ed, |d| {
            n = d.narrow_to_satin(&idx)?;
            Ok(())
        })
        .map_err(|e| format!("{e:#}"))?;
        self.replan_soon(ed);
        Ok(ToolResult::json(&json!({ "narrowed": n, "objects": self.objects_json(ed, &uids) })))
    }

    /// The objects with these uids, as they are now.
    pub fn objects_json(&self, ed: &Editor, uids: &[usize]) -> Vec<Value> {
        (0..ed.doc.shapes.len())
            .filter(|&i| uids.contains(&ed.doc.shapes[i].uid))
            .map(|i| self.object_json(ed, i))
            .collect()
    }

    /// `distort`: a Distort & Transform effect on objects' outlines, in
    /// place of any they have, or taken off them.
    pub fn tool_distort(&mut self, ed: &mut Editor, args: &Value) -> Result<ToolResult, String> {
        use crate::distort::{Effect, Kind as Which};
        let idx = self.resolve_many(ed, args.get("objects"))?;
        let uids: Vec<usize> = idx.iter().map(|&i| ed.doc.shapes[i].uid).collect();
        let names = "free-distort, pucker-bloat, roughen, transform, tweak, twist, zig-zag or none";
        let name = args
            .get("effect")
            .and_then(Value::as_str)
            .ok_or(format!("`effect` must be {names}"))?;
        let mut n = 0;
        if name == "none" {
            self.structural(ed, |d| {
                n = d.remove_effect(&idx)?;
                Ok(())
            })
            .map_err(|e| format!("{e:#}"))?;
            self.replan_soon(ed);
            return Ok(ToolResult::json(
                &json!({ "removed_from": n, "objects": self.objects_json(ed, &uids) }),
            ));
        }
        let which = Which::named(name).ok_or(format!("`effect` must be {names}"))?;
        // Its settings as the effect's own words, the ones given first
        // and its usual ones (in mm) after them for the rest.
        let usual = effect_words(&which.default_effect());
        let known: Vec<&str> = usual
            .split_ascii_whitespace()
            .skip(1)
            .filter_map(|w| w.split_once('=').map(|(k, _)| k))
            .collect();
        let mut words = name.to_string();
        match args.get("settings") {
            None | Some(Value::Null) => {}
            Some(Value::Object(given)) => {
                for (key, v) in given {
                    let k = key.replace('_', "-");
                    if !known.contains(&k.as_str()) {
                        return Err(format!(
                            "{name} has no setting `{key}`. It has: {}.",
                            known.join(", ").replace('-', "_")
                        ));
                    }
                    let flat = |v: &Value| -> Option<Vec<String>> {
                        match v {
                            Value::Number(x) => Some(vec![x.as_f64().filter(|x| x.is_finite())?.to_string()]),
                            Value::Array(a) => a.iter().map(|x| Some(x.as_f64()?.to_string())).collect(),
                            _ => None,
                        }
                    };
                    let value = match v {
                        Value::Bool(b) => (if *b { "1" } else { "0" }).to_string(),
                        // (Counted, not measured: said when it isn't a
                        // whole number, not read as the usual one.)
                        Value::Number(x) if matches!(k.as_str(), "copies" | "seed" | "reference") => x
                            .as_u64()
                            .or_else(|| x.as_f64().filter(|f| f.fract() == 0.0 && (0.0..=9e15).contains(f)).map(|f| f as u64))
                            .map(|n| n.to_string())
                            .ok_or(format!("`{key}` must be a whole number, 0 or more"))?,
                        Value::Number(x) => x.as_f64().filter(|x| x.is_finite()).map(|x| x.to_string()).ok_or(format!("`{key}` must be a number"))?,
                        Value::String(w) if k == "points" && (w == "smooth" || w == "corner") => w.clone(),
                        Value::Array(a) if k == "corners" => {
                            let all: Option<Vec<String>> =
                                a.iter().map(flat).collect::<Option<Vec<_>>>().map(|v| v.concat());
                            all.filter(|v| v.len() == 8)
                                .ok_or("`corners` must be four [x, y] points")?
                                .join(",")
                        }
                        _ => return Err(format!("`{key}` isn't a value {name} takes")),
                    };
                    words += &format!(" {k}={value}");
                }
            }
            Some(_) => return Err("`settings` must be an object".into()),
        }
        for w in usual.split_ascii_whitespace().skip(1) {
            words += &format!(" {w}");
        }
        let effect = Effect::read(&words).ok_or("that isn't an effect")?;
        let effect = effect_lengths(&effect, 10.0);
        let across = if args.get("together").and_then(Value::as_bool) == Some(true) {
            crate::document::Across::Together
        } else {
            crate::document::Across::Each
        };
        self.structural(ed, |d| {
            n = d.set_effect(&idx, &effect, across)?;
            Ok(())
        })
        .map_err(|e| format!("{e:#}"))?;
        self.replan_soon(ed);
        Ok(ToolResult::json(&json!({
            "effect": effect_words(&effect),
            "on": n,
            "objects": self.objects_json(ed, &uids),
        })))
    }

    /// Object `i`'s needle points, run by run, what each is of, and which
    /// runs the machine stops before (an appliqué's steps): its stitches
    /// as edited by hand, or as planned.
    #[allow(clippy::type_complexity)]
    pub fn stitches_of(
        &self,
        ed: &Editor,
        i: usize,
    ) -> Result<(Vec<Vec<P>>, Vec<Vec<crate::edited::Layer>>, Vec<bool>), String> {
        use crate::document::NoStitchEdit;
        let s = &ed.doc.shapes[i];
        let name = &ed.names[i];
        ed.doc.stitches_editable(i).map_err(|why| match why {
            NoStitchEdit::Trace => format!("{name} is part of a live trace: call convert_trace before editing its stitches"),
            NoStitchEdit::Text => format!(
                "{name} is text: its stitches are its letters'. Make it outlines first (create_outlines)"
            ),
            NoStitchEdit::NotSewn => format!("{name} isn't sewn: it has no stitches"),
            NoStitchEdit::ManyThreads => format!(
                "{name} is sewn in several threads: its stitches can't be edited one by one"
            ),
            NoStitchEdit::Unnamed => format!("{name}'s stitches can't be edited one by one"),
        })?;
        if s.stitches.is_none() && s.params.kind == Some(Kind::Manual) {
            return Err(format!(
                "{name} is manual stitches: its outline's points are its needle points (get_path, edit_path)"
            ));
        }
        let (runs, mut layers): (Vec<Vec<P>>, Vec<Vec<crate::edited::Layer>>) = match &s.stitches {
            Some(e) => (e.placed(s.origin), e.layers().to_vec()),
            None => ed.design.shape_stitches_marked(i).into_iter().unzip(),
        };
        let mut stops = match &s.stitches {
            Some(e) => e.stops().to_vec(),
            None => ed.design.shape_stitch_stops(i),
        };
        stops.resize(runs.len(), false);
        layers.resize(runs.len(), Vec::new());
        for (of, run) in layers.iter_mut().zip(&runs) {
            of.resize(run.len(), Default::default());
        }
        Ok((runs, layers, stops))
    }

    pub fn tool_get_stitches(&mut self, ed: &mut Editor, args: &Value) -> Result<ToolResult, String> {
        use crate::edited::Layer;
        /// The most points one call gives back.
        const MOST: usize = 800;
        let i = self.resolve(ed, args.get("object"))?;
        let (runs, layers, stops) = self.stitches_of(ed, i)?;
        let all = args.get("underlay").and_then(Value::as_bool) == Some(true);
        let near = Self::pair(args, "near_mm")?.map(|(x, y)| P::new(x * 10.0, y * 10.0));
        let radius = match args.get("radius_mm") {
            None | Some(Value::Null) => 50.0,
            Some(v) => v
                .as_f64()
                .filter(|r| r.is_finite() && *r > 0.0)
                .map(|r| r * 10.0)
                .ok_or("`radius_mm` must be a number above 0")?,
        };
        let count = |l: Layer| layers.iter().flatten().filter(|x| **x == l).count();
        let (mut given, mut more) = (0usize, 0usize);
        let mut out: Vec<Value> = Vec::new();
        for (r, run) in runs.iter().enumerate() {
            let mut pts: Vec<Value> = Vec::new();
            for (k, q) in run.iter().enumerate() {
                let l = layers[r][k];
                if (!all && l != Layer::Top) || near.is_some_and(|c| q.dist(c) > radius) {
                    continue;
                }
                if given == MOST {
                    more += 1;
                    continue;
                }
                given += 1;
                let (x, y) = (mm(q.x / 10.0), mm(q.y / 10.0));
                pts.push(match l {
                    Layer::Top => json!([k + 1, x, y]),
                    Layer::Underlay => json!([k + 1, x, y, "underlay"]),
                    Layer::Travel => json!([k + 1, x, y, "travel"]),
                });
            }
            if !pts.is_empty() {
                let mut one = json!({ "run": r + 1, "points": run.len(), "stitches": pts });
                if stops[r] {
                    one["after_stop"] = json!(true);
                }
                out.push(one);
            }
        }
        let mut r = json!({
            "object": ed.names[i],
            "index": i,
            "edited_by_hand": ed.doc.edited_by_hand(i),
            "needle_points": { "top": count(Layer::Top), "underlay": count(Layer::Underlay), "travel": count(Layer::Travel) },
            "runs": out,
        });
        if more > 0 {
            r["left_out"] = json!(more);
            r["note"] = json!(format!(
                "Only the first {MOST} are given: pass near_mm (and radius_mm) for the ones round a spot."
            ));
        }
        Ok(ToolResult::json(&r))
    }

    pub fn tool_edit_stitches(&mut self, ed: &mut Editor, args: &Value) -> Result<ToolResult, String> {
        let i = self.resolve(ed, args.get("object"))?;
        let edits = args.get("edits").and_then(Value::as_array).filter(|e| !e.is_empty());
        if args.get("discard").and_then(Value::as_bool) == Some(true) {
            if edits.is_some() {
                return Err("`discard` goes without `edits`: it lets go of them all".into());
            }
            if !ed.doc.edited_by_hand(i) {
                return Err(format!("{} has no stitch edits to discard", ed.names[i]));
            }
            self.structural(ed, |d| {
                d.set_stitches(i, None);
                Ok(())
            })
            .map_err(|e| format!("{e:#}"))?;
            self.replan_soon(ed);
            return Ok(ToolResult::json(&self.object_json(ed, i)));
        }
        const MAX_EDITS: usize = 2_000;
        const MAX_MM: f64 = 10_000.0;
        let edits = edits.ok_or("`edits` must be a list of one or more edits (or pass discard: true)")?;
        if edits.len() > MAX_EDITS {
            return Err(format!("`edits` accepts at most {MAX_EDITS} edits per call"));
        }
        let (mut runs, mut layers, stops) = self.stitches_of(ed, i)?;
        if runs.is_empty() {
            return Err(format!(
                "{} has no stitches to edit (it may be hidden or covered by overlap removal)",
                ed.names[i]
            ));
        }
        let mut total_pts: usize = runs.iter().map(Vec::len).sum();
        let point = |v: Option<&Value>, what: &str| -> Result<P, String> {
            let xy = v
                .and_then(Value::as_array)
                .filter(|a| a.len() == 2)
                .and_then(|a| Some((a[0].as_f64()?, a[1].as_f64()?)))
                .filter(|(x, y)| x.is_finite() && y.is_finite() && x.abs() <= MAX_MM && y.abs() <= MAX_MM)
                .ok_or(format!("`{what}` must be [x, y] in mm within ±{MAX_MM}"))?;
            Ok(P::new(xy.0 * 10.0, xy.1 * 10.0))
        };
        let in_bounds = |p: P| -> bool {
            let max = MAX_MM * 10.0;
            p.x.is_finite() && p.y.is_finite() && p.x.abs() <= max && p.y.abs() <= max
        };
        for (n, e) in edits.iter().enumerate() {
            let said = |why: String| format!("edit {}: {why}", n + 1);
            let op = e
                .get("op")
                .and_then(Value::as_str)
                .ok_or_else(|| said("`op` must be move, insert or delete".into()))?;
            // (Counted from 1; here from 0.)
            let number = |key: &str, most: usize, of: &str| -> Result<usize, String> {
                e.get(key)
                    .and_then(Value::as_u64)
                    .map(|k| k as usize)
                    .filter(|k| (1..=most).contains(k))
                    .map(|k| k - 1)
                    .ok_or_else(|| said(format!("`{key}` must be a number from 1 to {most} ({of})")))
            };
            let r = if e.get("run").is_none() && runs.len() == 1 {
                0
            } else {
                number("run", runs.len(), "the object's runs")?
            };
            let len = runs[r].len();
            match op {
                "move" => {
                    let k = number("point", len, "the run's points")?;
                    let next = match (e.get("to_mm"), e.get("by_mm")) {
                        (Some(to), None) => point(Some(to), "to_mm").map_err(said)?,
                        (None, Some(by)) => runs[r][k] + point(Some(by), "by_mm").map_err(said)?,
                        _ => return Err(said("give `to_mm` or `by_mm`".into())),
                    };
                    if !in_bounds(next) {
                        return Err(said(format!("resulting point is outside ±{MAX_MM} mm")));
                    }
                    runs[r][k] = next;
                }
                "insert" => {
                    if total_pts >= crate::edited::MAX_POINTS {
                        return Err(said("too many needle points".into()));
                    }
                    let k = number("after", len, "the run's points")?;
                    let at = match e.get("at_mm") {
                        Some(at) => point(Some(at), "at_mm").map_err(said)?,
                        None => match runs[r].get(k + 1) {
                            Some(&next) => runs[r][k].lerp(next, 0.5),
                            None => return Err(said("after the last point, give `at_mm`".into())),
                        },
                    };
                    // (Of what the point before it is: the underlay's,
                    // put in among the underlay.)
                    let of = layers[r][k];
                    runs[r].insert(k + 1, at);
                    layers[r].insert(k + 1, of);
                    total_pts += 1;
                }
                "delete" => {
                    let k = number("point", len, "the run's points")?;
                    runs[r].remove(k);
                    layers[r].remove(k);
                    total_pts = total_pts.saturating_sub(1);
                }
                _ => return Err(said("`op` must be move, insert or delete".into())),
            }
        }
        let origin = ed.doc.shapes[i].origin;
        let stitches = crate::edited::Stitches::stepped_at_origin(&runs, &layers, &stops, origin).ok_or(
            "an object keeps at least two needle points (to leave it out, set_object kind skip)",
        )?;
        let points = stitches.count();
        self.structural(ed, |d| {
            d.set_stitches(i, Some(stitches));
            Ok(())
        })
        .map_err(|e| format!("{e:#}"))?;
        self.replan_soon(ed);
        let mut r = self.object_json(ed, i);
        r["needle_points"] = json!(points);
        Ok(ToolResult::json(&r))
    }

    pub fn tool_round_corners(&mut self, ed: &mut Editor, args: &Value) -> Result<ToolResult, String> {
        let idx = self.resolve_many(ed, args.get("objects"))?;
        let r = args.get("radius_mm").and_then(Value::as_f64).unwrap_or(1.5);
        if !(r.is_finite() && r > 0.0) {
            return Err("radius_mm must be a positive number".into());
        }
        let kind = match args.get("kind").and_then(Value::as_str) {
            None | Some("round") => crate::bezier::CornerKind::Round,
            Some("inverted") => crate::bezier::CornerKind::Inverted,
            Some("chamfer") => crate::bezier::CornerKind::Chamfer,
            Some(k) => return Err(format!("kind must be round, inverted or chamfer, not {k}")),
        };
        let mut n = 0;
        let (redo, cleared) = self.structural_keeping_redo(ed, |d| {
            n = d.round_corners(&idx, r.min(50.0) * 10.0, kind, &[])?;
            Ok(())
        })?;
        if n == 0 {
            // Nothing changed: no undo step, and redo as it was.
            ed.undo.pop();
            ed.redo = redo;
            ed.redo_cleared = cleared;
            return Ok(ToolResult::text(
                "No sharp corners to round on those objects.",
            ));
        }
        self.replan_soon(ed);
        Ok(ToolResult::text(format!("Rounded {n} corners.")))
    }

    /// A structural change that may turn out to change nothing: what could
    /// be redone before it is handed back, to put back if so (taken, not
    /// copied: it's whole documents).
    pub fn structural_keeping_redo(
        &mut self,
        ed: &mut Editor,
        f: impl FnOnce(&mut Document) -> anyhow::Result<()>,
    ) -> Result<(Vec<Document>, u64), String> {
        let redo = std::mem::take(&mut ed.redo);
        let cleared = ed.redo_cleared;
        match self.structural(ed, f) {
            Ok(()) => Ok((redo, cleared)),
            Err(e) => {
                ed.redo = redo;
                ed.redo_cleared = cleared;
                Err(format!("{e:#}"))
            }
        }
    }

    /// Re-plan after an edit now, or (in a batch or deferred call) once it's done.
    pub fn replan_soon(&mut self, ed: &mut Editor) {
        if ed.batching || ed.defer_plan {
            ed.dirty = true;
            // Names are cheap, and later steps refer to objects by them.
            ed.names = ed.doc.object_names();
        } else {
            self.replan(ed);
        }
    }

    pub fn dirty_needs_plan(&self, ed: &Editor) -> bool {
        ed.design.per_shape.len() != ed.doc.shapes.len()
            || ed.names.len() != ed.doc.shapes.len()
    }

    pub fn tool_add_svg(&mut self, ed: &mut Editor, args: &Value) -> Result<ToolResult, String> {
        let svg = args
            .get("svg")
            .and_then(Value::as_str)
            .ok_or("`svg` is required")?;
        let num = |k: &str| args.get(k).and_then(Value::as_f64);
        let place = Placement {
            center_mm: Some((num("x_mm").unwrap_or(0.0), num("y_mm").unwrap_or(0.0))),
            width_mm: num("width_mm").filter(|v| *v > 0.0),
            height_mm: num("height_mm").filter(|v| *v > 0.0),
        };
        let replace = args
            .get("replace")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let mut added = Vec::new();
        self.structural(ed, |d| {
            if replace {
                // A new document for the same job: its fabric, hoop,
                // machine and the rest stay.
                empty_for_the_same_job(d);
            }
            added = d.add_svg(svg, place)?;
            Ok(())
        })
        .map_err(|e| format!("{e:#}"))?;
        if replace {
            ed.selected = None;
        }
        self.replan_soon(ed);
        self.fit_view();
        let objs: Vec<Value> = added.iter().map(|&i| self.object_json(ed, i)).collect();
        Ok(ToolResult::json(&json!({
            "added": objs,
            "total_objects": ed.doc.shapes.len(),
            "design_problems": ed.issues.iter().filter(|x| x.shape.is_none()).map(|x| issue_json(x, &ed.names)).collect::<Vec<_>>(),
        })))
    }

    /// `on_path` for add_text / edit_text: the object, its outline relative
    /// to its center (the text's baseline), and that center (units).
    /// The path that text was just put on isn't sewn itself. Made part of
    /// the text's own undo step (the step is taken first, so undoing it
    /// brings the path back as it was, and text that couldn't be made
    /// leaves the path alone).
    pub fn unsew_baseline(&mut self, ed: &mut Editor, uid: Option<usize>) {
        if let Some(k) = uid.and_then(|u| ed.doc.shapes.iter().position(|s| s.uid == u)) {
            ed.doc.shapes[k].params.kind = Some(Kind::Skip);
            ed.stable = ed.doc.clone();
        }
    }

    pub fn path_for_text(
        &mut self,
        ed: &mut Editor,
        v: Option<&Value>,
    ) -> Result<Option<(usize, crate::bezier::BezPath, P)>, String> {
        let Some(v) = v.filter(|v| !v.is_null()) else {
            return Ok(None);
        };
        let i = self.resolve(ed, Some(v))?;
        let path = ed.doc
            .edit_path(i)
            .map_err(|e| format!("{} can't be a baseline: {e:#}", ed.names[i]))?;
        let b = crate::bezier::bounds(&path);
        let c = b.center();
        let rel = crate::bezier::transform(&path, crate::geom::translation(P::default() - c));
        Ok(Some((i, rel, c)))
    }

    pub fn tool_delete_object(&mut self, ed: &mut Editor, args: &Value) -> Result<ToolResult, String> {
        let list: Vec<Value> = match (args.get("objects"), args.get("object")) {
            (Some(Value::Array(a)), _) if !a.is_empty() => a.clone(),
            (Some(Value::Array(_)), _) => return Err("`objects` is empty".into()),
            (Some(v), _) | (None, Some(v)) => vec![v.clone()],
            (None, None) => return Err("`object` (or `objects`) is required".into()),
        };
        // An outline named after its shape went (with it, by an earlier
        // step): already done, not a failure that undoes a whole batch.
        let mut idx: Vec<usize> = Vec::new();
        let mut already: Vec<String> = Vec::new();
        for v in &list {
            match self.resolve(ed, Some(v)) {
                Ok(i) => {
                    // (Not by part of a name: "sun", once deleted, would
                    // be "sunbeam" the second time it's asked.)
                    self.named_in_full(ed, Some(v), i)?;
                    if !idx.contains(&i) {
                        idx.push(i);
                    }
                }
                Err(e) => match v.as_str() {
                    Some(n) if ed.deleted_names.iter().any(|d| d == n) => {
                        already.push(n.to_string());
                    }
                    _ => return Err(e),
                },
            }
        }
        // (A shape's outline goes with it.)
        let mut gone = ed.doc.with_outlines(&idx);
        let requested = gone.len();
        ed.doc.expand_traces(&mut gone);
        if gone.len() != requested {
            return Err("Name every member to delete a trace, or call convert_trace first".into());
        }
        let names: Vec<String> = gone.iter().map(|&i| ed.names[i].clone()).collect();
        if !gone.is_empty() {
            self.structural(ed, |d| d.delete_many(&gone))
                .map_err(|e| e.to_string())?;
            // (Remembered, a few hundred at most.)
            ed.deleted_names.extend(names.iter().cloned());
            let over = ed.deleted_names.len().saturating_sub(300);
            ed.deleted_names.drain(..over);
            ed.selected = ed.selected
                .filter(|&u| ed.doc.shapes.iter().any(|s| s.uid == u));
        }
        let mut said = Vec::new();
        if !names.is_empty() {
            said.push(format!("Deleted {}.", names.join(", ")));
        }
        if !already.is_empty() {
            said.push(format!(
                "{} already went with {}.",
                already.join(", "),
                if already.len() == 1 {
                    "its shape"
                } else {
                    "their shapes"
                }
            ));
        }
        Ok(ToolResult::text(said.join(" ")))
    }

    pub fn tool_set_object(&mut self, ed: &mut Editor, args: &Value) -> Result<ToolResult, String> {
        let mut i = self.resolve(ed, args.get("object"))?;
        // (A traced photo is one object, set as any photo is. A traced
        // path takes a thread alone.)
        let only_color = args
            .as_object()
            .is_some_and(|o| o.keys().all(|k| matches!(k.as_str(), "object" | "objects" | "color" | "terse")));
        if ed.doc.trace_id(i).is_some() && ed.doc.shapes[i].photo.is_none() && !only_color {
            return Err("This object is part of a live trace, where only `color` can be set. Call convert_trace first to change its stitches or shape".into());
        }
        // A line made a fill-type stitch is filled first: closed into a
        // shape (a drawn path can always be filled, closed or not).
        if let Some(k) = args.get("kind").and_then(Value::as_str).and_then(Kind::parse)
            && ed.doc.lettering(i).is_none()
            && crate::editor::objects::kinds_once_filled(&ed.doc.shapes[i]).contains(&k)
        {
            // (The filled shape takes the line's place, in the order and
            // in the selection.)
            let was: Vec<usize> = ed.sel_indices();
            let mut filled = Vec::new();
            self.structural(ed, |d| {
                filled = d.fill_lines(&[i], k)?;
                Ok(())
            })
            .map_err(|e| format!("{e:#}"))?;
            ed.names = ed.doc.object_names();
            let new = *filled.first().ok_or("the line couldn't be filled")?;
            if was.contains(&i) {
                let now: Vec<usize> = was.iter().map(|&j| if j == i { new } else { j }).collect();
                ed.set_selection(&now);
            }
            i = new;
            // (Only its stitch type asked for: it has it, in one undo step.)
            let only_kind = args.as_object().is_some_and(|o| o.keys().all(|k| matches!(k.as_str(), "object" | "objects" | "kind")));
            if only_kind {
                self.replan_soon(ed);
                return Ok(ToolResult::json(&self.object_json(ed, i)));
            }
        }
        let shape = &ed.doc.shapes[i];
        let mut p: Params = shape.params.clone();
        let mut color = shape.color;
        let paint = shape.paint;
        let allowed = allowed_kinds(shape);
        let num = |k: &str| -> Result<Option<Option<f64>>, String> {
            match args.get(k) {
                None => Ok(None),
                Some(Value::Null) => Ok(Some(None)),
                Some(v) => v
                    .as_f64()
                    .filter(|x| x.is_finite())
                    .map(|x| Some(Some(x)))
                    .ok_or(format!("`{k}` must be a number")),
            }
        };
        let flag = |k: &str| -> Result<Option<Option<bool>>, String> {
            match args.get(k) {
                None => Ok(None),
                Some(Value::Null) => Ok(Some(None)),
                Some(v) => v
                    .as_bool()
                    .map(|x| Some(Some(x)))
                    .ok_or(format!("`{k}` must be true, false or null")),
            }
        };
        if let Some(k) = args.get("kind") {
            let k = k.as_str().and_then(Kind::parse).ok_or(
                "`kind` must be fill, satin, run, contour, blanket, couching, applique, meander, ripple, cross, tartan, motif, manual, photo or skip",
            )?;
            if !allowed.contains(&k) {
                let why = if matches!(ed.doc.shapes[i].geometry, Geometry::Stroke { .. }) {
                    "it's a stroke"
                } else if ed.doc.shapes[i].photo.is_some() {
                    "it's a photo"
                } else if k == Kind::Photo {
                    "only a photo object can be sewn as photo"
                } else {
                    "that stitch type doesn't fit this shape"
                };
                return Err(format!(
                    "{} can't be {} ({why}; use {})",
                    ed.names[i],
                    k.name(),
                    allowed
                        .iter()
                        .map(|k| k.name())
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
            }
            if !matches!(k, Kind::Contour | Kind::Skip) {
                p.open = None;
            }
            p.kind = Some(k);
        }
        if let Some(v) = num("angle")? {
            p.angle = v.map(crate::editor::objects::normalize_angle);
        }
        // (First: how wide and how far apart it may be sewn go by it.)
        if let Some(v) = args.get("applique_cover") {
            use crate::params::AppliqueCover;
            let cover = match v {
                Value::Null => None,
                _ => Some(
                    v.as_str()
                        .and_then(AppliqueCover::parse)
                        .ok_or("`applique_cover` must be satin, e or v")?,
                ),
            }
            .filter(|c| *c != AppliqueCover::Satin);
            if cover != p.applique_cover {
                // (A satin's width and density aren't a line of prongs'.)
                if args.get("width_mm").is_none() {
                    p.width = None;
                }
                if args.get("spacing_mm").is_none() {
                    p.spacing = None;
                }
            }
            p.applique_cover = cover;
        }
        if let Some(v) = num("spacing_mm")? {
            // (The open stitches are spaced wider than rows of fill: as
            // far as their panels go.)
            let (least, most) = spacing_range(&p);
            p.spacing = v.map(|x| x.clamp(least, most));
        } else if args.get("kind").is_some() {
            // (A wide meander made a fill keeps rows a fill can have.)
            let (least, most) = spacing_range(&p);
            p.spacing = p.spacing.map(|x: f64| x.clamp(least, most));
        }
        if let Some(v) = num("length_mm")? {
            p.len = v.map(|x| x.clamp(0.5, 12.0));
        }
        if let Some(v) = num("pull_mm")? {
            p.pull = v.map(|x| x.clamp(0.0, 1.0));
        }
        if let Some(v) = num("underlay_spacing_mm")? {
            use crate::params::{MIN_UNDERLAY_SPACING_MM, MAX_UNDERLAY_SPACING_MM};
            p.underlay_spacing = v.map(|x| x.clamp(MIN_UNDERLAY_SPACING_MM, MAX_UNDERLAY_SPACING_MM));
        }
        if let Some(v) = num("underlay_inset_mm")? {
            p.underlay_inset = v.map(|x| x.clamp(0.0, crate::params::MAX_UNDERLAY_INSET_MM));
        }
        if let Some(v) = num("underlay_length_mm")? {
            use crate::params::{MIN_UNDERLAY_LEN_MM, MAX_UNDERLAY_LEN_MM};
            p.underlay_len = v.map(|x| x.clamp(MIN_UNDERLAY_LEN_MM, MAX_UNDERLAY_LEN_MM));
        }
        if let Some(v) = num("underlay_angle_deg")? {
            use crate::params::{MIN_UNDERLAY_ANGLE_DEG, MAX_UNDERLAY_ANGLE_DEG};
            p.underlay_angle = v.map(|x| x.clamp(MIN_UNDERLAY_ANGLE_DEG, MAX_UNDERLAY_ANGLE_DEG));
        }
        if let Some(v) = num("width_mm")? {
            let (least, most) = match p.kind {
                Some(Kind::Couching) => {
                    let r = crate::params::defaults::COUCHING_WIDTH_MM;
                    (*r.start(), *r.end())
                }
                Some(Kind::Applique) if !p.applique_cover().tacks() => {
                    let r = crate::params::defaults::APPLIQUE_PRONG_WIDTH_MM;
                    (*r.start(), *r.end())
                }
                _ => (0.3, 15.0),
            };
            p.width = v.map(|x| x.clamp(least, most));
        }
        if let Some(v) = num("satin_position_pct")? {
            p.satin_position = v.map(|x| x.clamp(0.0, 100.0));
        }
        if let Some(v) = args.get("satin_brush") {
            p.set_satin_brush(match v {
                Value::Null => None,
                _ => Some(v.as_str().and_then(crate::stitch::satin::SatinBrush::parse)
                    .ok_or("`satin_brush` must be round, flat, oval or tapered")?),
            });
        }
        if let Some(v) = args.get("applique_tack") {
            use crate::params::AppliqueTack;
            p.applique_tack = match v {
                Value::Null => None,
                _ => Some(
                    v.as_str()
                        .and_then(AppliqueTack::parse)
                        .ok_or("`applique_tack` must be off, zigzag, e, v or run")?,
                ),
            }
            .filter(|t| *t != AppliqueTack::Zigzag);
        }
        if let Some(v) = args.get("satin_corner") {
            use crate::stitch::satin::SatinCorner;
            p.satin_corner = match v {
                Value::Null => None,
                _ => Some(v.as_str().and_then(SatinCorner::parse)
                    .ok_or("`satin_corner` must be auto, hand, mitre or cap")?),
            }
            .filter(|c| *c != SatinCorner::Auto);
        }
        if let Some(v) = num("satin_brush_angle")? {
            if v.is_some() && p.satin_brush.and_then(|b| b.axis()).is_none() {
                return Err("`satin_brush_angle` is a flat or an oval satin_brush's: set `satin_brush` to one of them".into());
            }
            p.set_satin_brush_angle(v.map(|a| a.rem_euclid(180.0)));
        }
        if let Some(v) = flag("border")? {
            p.border = v;
        }
        if let Some(v) = flag("underlay")? {
            p.underlay = v;
        }
        if let Some(v) = flag("short_stitches")? {
            p.short_stitches = v;
        }
        if let Some(v) = num("cell_mm")? {
            p.cell = v.map(|x| x.clamp(1.0, 10.0));
        }
        use crate::stitch::fill::{FeatherPosition, FeatherSide, Texture};
        if let Some(value) = args.get("texture") {
            match value {
                Value::Null => {
                    p.stagger = None;
                    p.randomness = None;
                    p.feather = None;
                    p.feather_side = None;
                    p.feather_position = None;
                }
                _ => p.set_fill_texture(match value.as_str() {
                    Some("standard") => Texture::STANDARD,
                    Some("natural") => Texture::NATURAL,
                    Some("fur") => Texture::FUR,
                    Some("thread_painting") => Texture::THREAD_PAINTING,
                    _ => return Err("Unknown fill texture".into()),
                }),
            }
        }
        if let Some(v) = num("stagger")? {
            p.stagger = v.map(|x| (x.round() as u32).clamp(1, Texture::MAX_STAGGER));
        }
        if let Some(v) = num("randomness")? {
            p.randomness = v.map(|x| x.clamp(0.0, 100.0));
        }
        if let Some(v) = num("feather_mm")? {
            p.feather = v.map(|x| x.clamp(0.0, Texture::MAX_DEPTH));
        }
        if let Some(v) = args.get("feather_side") {
            p.feather_side = match v {
                Value::Null => None,
                _ => Some(v.as_str().and_then(FeatherSide::parse)
                    .ok_or("`feather_side` must be start, end or both")?),
            };
        }
        if let Some(v) = args.get("feather_position") {
            p.feather_position = match v {
                Value::Null => None,
                _ => Some(v.as_str().and_then(FeatherPosition::parse)
                    .ok_or("`feather_position` must be inside or outside")?),
            };
        }
        if let Some(v) = num("fade")? {
            // (0 is kept, and saved as `fade=0`: in a group that fades,
            // it's how this one doesn't. `null` goes back to the group's.)
            p.fade = v.map(|x| x.clamp(-100.0, 100.0));
            // (Stops would go before it.)
            p.stops = None;
        }
        if let Some(v) = args.get("color_stops") {
            p.stops = match v {
                Value::Null => None,
                _ => Some(color_stops(v).ok_or(
                    "`color_stops` must be 2 to 8 of {at, color, opacity}, at and opacity from 0 to 100 and color #rrggbb, \
                     one of them without a color (the object's own), or null",
                )?),
            };
        }
        if let Some(v) = num("split_mm")? {
            p.split = v.map(|x| x.max(0.0));
        }
        if let Some(v) = num("satin_edge_a_pct")? {
            p.edge_a = v.map(|x| x.clamp(0., 40.));
        }
        if let Some(v) = num("satin_edge_b_pct")? {
            p.edge_b = v.map(|x| x.clamp(0., 40.));
        }
        if let Some(v) = num("ripple_rows")? {
            p.ripple_lines = v.map(|x| x.round().clamp(2., 100.));
        }
        if let Some(v) = flag("ripple_reverse")? {
            p.ripple_reverse = v;
        }
        if let Some(v) = num("split_randomness")? {
            p.split_random = v.map(|x| x.clamp(0.0, 100.0));
        }
        if let Some(v) = num("lean")? {
            p.lean = v
                .map(|x| x.clamp(-crate::params::MAX_LEAN, crate::params::MAX_LEAN))
                .filter(|x| *x != 0.0);
        }
        let distance = around_mm(args, "applique_distance_mm")?;
        if distance.is_some() && ed.doc.arounds(&[i]).is_empty() {
            return Err(format!(
                "{} isn't an appliqué that add_applique_around made, or its outline has been changed since: it has no distance to set",
                ed.names[i]
            ));
        }
        if let Some(v) = flag("applique_material")? {
            p.applique_material = v.filter(|&x| x);
        }
        if let Some(v) = flag("applique_place_twice")? {
            p.applique_place_twice = v.filter(|&x| x);
        }
        if let Some(v) = flag("even")? {
            p.even = v.filter(|&x| x != crate::params::defaults::SATIN_EVEN);
        }
        if let Some(v) = flag("cut")? {
            // (Cut is the default: only not cutting is recorded.)
            p.cut = v.filter(|&x| !x);
        }
        if let Some(v) = flag("mitred")? {
            p.mitred = v.filter(|&x| x);
        }
        match args.get("rails") {
            None => {}
            Some(Value::Null) => p.rails = None,
            Some(v) => {
                let pair: Option<(u32, u32)> =
                    v.as_array().filter(|a| a.len() == 2).and_then(|a| {
                        let n = |x: &Value| x.as_u64().and_then(|n| u32::try_from(n).ok());
                        Some((n(&a[0])?, n(&a[1])?))
                    });
                let subpaths = match &ed.doc.shapes[i].geometry {
                    Geometry::Stroke { lines, .. } => lines.len() as u32,
                    Geometry::Fill { .. } => 0,
                };
                match pair {
                    Some((a, b))
                        if a != b && a >= 1 && b >= 1 && a <= subpaths && b <= subpaths =>
                    {
                        p.rails = Some((a, b))
                    }
                    _ if subpaths < 2 => {
                        return Err(
                            "`rails` picks two of an object's strokes as a satin's rails: this object has no strokes to pick from (it's a filled shape, or one line)"
                                .into(),
                        );
                    }
                    _ => {
                        return Err(format!(
                            "`rails` must be two different subpath numbers from 1 to {subpaths} (this object's subpaths), or null"
                        ));
                    }
                }
            }
        }
        if let Some(v) = num("repeats")? {
            p.repeats = v.map(|x| x.clamp(1.0, 9.0) as u32);
        }
        if let Some(v) = num("start")? {
            p.start = v.map(along);
        }
        if let Some(v) = num("end")? {
            p.end = v.map(along);
        }
        // A point in mm, kept as where along the outline is nearest it (not
        // an agent_set mark: it's a place, not a cut or a join).
        for (k, slot) in [("start_mm", &mut p.start), ("end_mm", &mut p.end), ("contour_join_mm", &mut p.join_at)] {
            match args.get(k) {
                None => {}
                Some(Value::Null) => *slot = None,
                Some(v) => {
                    let q = v
                        .as_array()
                        .filter(|q| q.len() == 2)
                        .and_then(|q| {
                            let n = |v: &Value| v.as_f64().filter(|x| x.abs() <= 1000.0);
                            Some(P::new(n(&q[0])? * 10.0, n(&q[1])? * 10.0))
                        })
                        .ok_or(format!("{k} must be a point [x, y] in mm, or null"))?;
                    *slot = Some(
                        crate::design::outline_param(&ed.doc.shapes[i].geometry, q)
                            .ok_or(format!("{} has no outline to put {k} on", ed.names[i]))?,
                    );
                }
            }
        }
        match args.get("contour_center_mm") {
            None => {}
            Some(Value::Null) => p.middle = None,
            Some(v) => {
                let n = |k: usize| v[k].as_f64().filter(|x| x.abs() <= 1000.0);
                let (Some(x), Some(y), Some(2)) = (n(0), n(1), v.as_array().map(Vec::len)) else {
                    return Err("contour_center_mm must be a point [x, y] in mm, or null".into());
                };
                p.middle = Some(crate::design::contour_middle_from(&ed.doc.shapes[i], P::new(x * 10.0, y * 10.0)));
            }
        }
        if let Some(v) = flag("trim_before")? {
            p.trim_before = v.and_then(|on| shape.trim_before_setting(on));
        }
        if let Some(v) = flag("trim")? {
            p.trim = v.filter(|&x| x);
            if p.trim.is_some() {
                p.join = None;
            }
        }
        match args.get("join") {
            None => {}
            Some(Value::Null) => p.join = None,
            Some(v) => {
                let join = v.as_str().and_then(crate::params::Join::parse);
                if join.is_none() {
                    return Err("join is \"jump\", \"run\" or null".into());
                }
                p.join = join;
                p.trim = None;
            }
        }
        match args.get("route_mm") {
            None => {}
            Some(Value::Null) => p.via = None,
            Some(Value::Array(a)) if a.len() <= 40 => {
                let pts: Option<Vec<crate::params::LinePoint>> = a
                    .iter()
                    .map(|q| {
                        let q = q.as_array().filter(|q| q.len() == 2 || q.len() == 6)?;
                        // (To a tenth of a millimetre: it's kept in the name.)
                        let n = |k: usize| {
                            let v = q.get(k).map_or(Some(0.0), |v| v.as_f64())?;
                            (v.abs() <= 1000.0).then_some((v * 10.0).round() / 10.0)
                        };
                        Some(crate::params::LinePoint {
                            x: n(0)?,
                            y: n(1)?,
                            h_in: (n(2)?, n(3)?),
                            h_out: (n(4)?, n(5)?),
                        })
                    })
                    .collect();
                p.via = Some(pts.ok_or("route_mm must be points [[x, y], …] in mm")?);
            }
            Some(_) => {
                return Err("route_mm must be up to 40 points [[x, y], …], [] or null".into());
            }
        }
        // A fill's direction line: laid by hand, down its middle, or none.
        enum Line {
            Keep,
            None,
            Follow,
            Shape(crate::document::RowShape),
            Along(crate::bezier::SubPath),
        }
        let line = match args.get("direction_mm") {
            None => Line::Keep,
            Some(Value::Null) => Line::None,
            Some(Value::Array(a)) if a.is_empty() => Line::None,
            Some(Value::String(w)) if w == "follow" => Line::Follow,
            Some(Value::String(w)) if crate::document::RowShape::from_name(w).is_some() => {
                Line::Shape(crate::document::RowShape::from_name(w).unwrap())
            }
            Some(Value::Array(a)) if (2..=crate::params::MAX_LINE).contains(&a.len()) => {
                let anchors: Option<Vec<crate::bezier::Anchor>> = a
                    .iter()
                    .map(|q| {
                        let q = q.as_array().filter(|q| q.len() == 2 || q.len() == 6)?;
                        let n = |k: usize| {
                            let v = q.get(k).map_or(Some(0.0), |v| v.as_f64())?;
                            (v.abs() <= 1000.0).then_some(v * 10.0)
                        };
                        let at = P::new(n(0)?, n(1)?);
                        Some(crate::bezier::Anchor {
                            p: at,
                            h_in: at + P::new(n(2)?, n(3)?),
                            h_out: at + P::new(n(4)?, n(5)?),
                        })
                    })
                    .collect();
                Line::Along(crate::bezier::SubPath {
                    anchors: anchors.ok_or("direction_mm must be points [[x, y], …] in mm")?,
                    closed: false,
                })
            }
            Some(_) => {
                return Err(
                    "direction_mm must be 2 to 64 points [[x, y], …], \"follow\", \"arc\", \"peak\", \"wave\", [] or null".into(),
                );
            }
        };
        if !matches!(line, Line::Keep | Line::None)
            && !(p.kind.unwrap_or(Kind::Fill) == Kind::Fill
                && matches!(shape.geometry, Geometry::Fill { .. }))
        {
            return Err(format!(
                "{} isn't sewn as a fill: only a fill's rows follow a direction line",
                ed.names[i]
            ));
        }
        if matches!(line, Line::None) {
            p.straighten_rows();
        }
        // A satin's stitch directions, and its breaks.
        let directions = lines_mm(args, "satin_directions_mm")?;
        let breaks = lines_mm(args, "satin_breaks_mm")?;
        let lays = directions.is_some() || breaks.is_some();
        if lays
            && !(p.kind == Some(Kind::Satin)
                && !p.is_border()
                && matches!(shape.geometry, Geometry::Fill { .. }))
        {
            return Err(format!(
                "{} isn't a filled shape sewn in satin: only that takes satin_directions_mm and satin_breaks_mm (a two-rail satin's stitches follow its rungs: edit_path)",
                ed.names[i]
            ));
        }
        match args.get("satin_style") {
            None => {}
            Some(Value::Null) => p.style = None,
            Some(v) => {
                use crate::stitch::satin::SatinStyle;
                let style = v.as_str().and_then(SatinStyle::parse).ok_or("satin_style must be satin, s or zigzag")?;
                p.style = (style != SatinStyle::Plain).then_some(style);
            }
        }
        match args.get("satin_threads") {
            None => {}
            Some(Value::Null) => p.colors = None,
            Some(v) => {
                let colors = v
                    .as_array()
                    .filter(|a| (2..=4).contains(&a.len()))
                    .and_then(|a| a.iter().map(|c| parse_hex(c.as_str()?)).collect::<Option<Vec<_>>>())
                    .ok_or("satin_threads must be two to four colors #rrggbb, or null")?;
                p.colors = Some(colors);
            }
        }
        if args.get("motif").is_some() {
            p.pattern_id = None;
        }
        match args.get("motif") {
            None => {}
            // (With all that's the pattern's: its tile, layout and
            // Pattern only would be the next motif's otherwise.)
            Some(Value::Null) => p.clear_pattern(),
            Some(Value::Array(a)) => {
                let lines: Option<Vec<Vec<(f64, f64)>>> = a
                    .iter()
                    .map(|l| {
                        l.as_array()?
                            .iter()
                            .map(|q| {
                                let q = q.as_array().filter(|q| q.len() == 2)?;
                                let n = |v: &Value| v.as_f64().filter(|x| x.abs() <= 100.0);
                                // (To a hundredth of a millimetre: it's kept in the name.)
                                Some((
                                    (n(&q[0])? * 100.0).round() / 100.0,
                                    (n(&q[1])? * 100.0).round() / 100.0,
                                ))
                            })
                            .collect::<Option<Vec<_>>>()
                    })
                    .collect();
                let lines = lines
                    .filter(|ls| ls.iter().all(|l| l.len() >= 2) && !ls.is_empty())
                    .ok_or("motif must be lines [[[x, y], …], …] in mm (each of 2 points or more, within 100 mm), an object's name, or null")?;
                if lines.iter().map(Vec::len).sum::<usize>() > 400 {
                    return Err("motif has more than 400 points: draw it simpler".into());
                }
                p.motif = Some(lines);
            }
            Some(v) => {
                // SVG path data in mm ("M0 4 C1 2 …"), as agents tend to
                // draw: its lines, as an object's would be read; else the
                // name of an object whose path is the motif.
                let d = v.as_str().map(str::trim).filter(|d| {
                    d.starts_with(['M', 'm'])
                        && d[1..].trim_start().starts_with(|c: char| c.is_ascii_digit() || c == '-' || c == '.')
                });
                let (mut lines, what) = match d {
                    Some(d) => {
                        let path = crate::bezier::from_svg_d(d);
                        let lines: Vec<(crate::geom::Polyline, bool)> = path
                            .iter()
                            .map(|sp| {
                                let mut l: Vec<P> = Vec::new();
                                for (a, b) in sp.segments() {
                                    let pts = crate::bezier::sample(&sp.cubic(a, b), 12);
                                    let skip = usize::from(!l.is_empty());
                                    l.extend(pts.into_iter().skip(skip).map(|q| P::new(q.x * 10.0, q.y * 10.0)));
                                }
                                (l, false)
                            })
                            .filter(|(l, _)| l.len() >= 2)
                            .collect();
                        if lines.is_empty() {
                            return Err("motif path data draws no lines".into());
                        }
                        let g = crate::svg::Geometry::Stroke { lines, width: 0.0 };
                        (crate::design::motif_lines(&g), "The motif path".to_string())
                    }
                    None => {
                        let j = self.resolve(ed, Some(v))?;
                        if j == i {
                            return Err("an object can't be its own motif".into());
                        }
                        (
                            crate::design::motif_lines(&ed.doc.shapes[j].geometry),
                            ed.names[j].clone(),
                        )
                    }
                };
                simplify_pattern(&mut lines);
                if lines.is_empty() {
                    return Err(format!("{what} has no lines to make a motif of"));
                }
                if lines.iter().map(Vec::len).sum::<usize>() > 400 {
                    return Err(format!("{what} has more than 400 points: simplify it first"));
                }
                p.motif = Some(lines);
            }
        }
        match args.get("tile_mm") {
            None => {}
            Some(Value::Null) => p.tile = None,
            Some(v) => {
                let wh = v
                    .as_array()
                    .filter(|a| a.len() == 2)
                    .and_then(|a| Some((a[0].as_f64()?, a[1].as_f64()?)))
                    .filter(|(w, h)| w.is_finite() && h.is_finite())
                    .ok_or("tile_mm must be [width, height] in mm, or null")?;
                p.tile = Some((wh.0.clamp(2.0, 50.0), wh.1.clamp(2.0, 50.0)));
            }
        }
        match args.get("layout") {
            None => {}
            Some(Value::Null) => p.layout = None,
            Some(v) => {
                p.layout = Some(
                    v.as_str()
                        .and_then(crate::stitch::motif::Layout::parse)
                        .ok_or("layout must be grid, brick, brickcol, hex or hexcol")?,
                )
            }
        }
        if let Some(v) = flag("pattern_only")? {
            // (Its own motif, or one its group gives it.)
            let motif = p.motif.is_some()
                || shape.groups.iter().any(|id| crate::params::Params::parse(id).motif.is_some());
            if v == Some(true) && !(p.kind.unwrap_or(Kind::Fill) == Kind::Fill && motif) {
                return Err(format!(
                    "{} isn't a fill with a pattern: pattern_only is for one that has a motif",
                    ed.names[i]
                ));
            }
            p.only_pattern = v;
        }
        if let Some(v) = flag("spiral")? {
            p.set_spiral(v == Some(true));
        }
        {
            use crate::stitch::{contour::{Follow, RingJoin, Rows}, couching::Start};
            let word = |k: &str| match args.get(k) {
                None => Ok(None),
                Some(Value::Null) => Ok(Some(None)),
                Some(v) => v.as_str().map(|s| Some(Some(s))).ok_or(format!("`{k}` must be a word or null")),
            };
            if let Some(v) = word("contour_follow")? {
                p.follow = v.map(|s| Follow::parse(s).ok_or("`contour_follow` must be shape, circle or null")).transpose()?;
            }
            if let Some(v) = word("contour_rows")? {
                p.rows = v.map(|s| Rows::parse(s).ok_or("`contour_rows` must be even, flexible or null")).transpose()?;
            }
            if let Some(v) = word("contour_corners")? {
                p.bends = v.map(|s| crate::stitch::contour::Bends::parse(s).ok_or("`contour_corners` must be round, sharp or null")).transpose()?;
            }
            if let Some(v) = word("contour_rings")? {
                p.rings = v.map(|s| RingJoin::parse(s).ok_or("`contour_rings` must be sewn, cut or null")).transpose()?;
            }
            if let Some(v) = word("contour_start")? {
                p.from = match v {
                    None => None,
                    Some("center") => Some(Start::Center),
                    Some("edge") => Some(Start::Edge),
                    Some(_) => return Err("`contour_start` must be center, edge or null".into()),
                };
            }
        }
        if let Some(v) = flag("stop")? {
            p.stop = v.filter(|&x| x);
            p.piece_stop = false;
        }
        if let Some(v) = flag("hidden")? {
            p.hide = v.filter(|&x| x);
        }
        if let Some(v) = flag("locked")? {
            p.lock = v.filter(|&x| x);
        }
        match args.get("fill_underlay") {
            None => {}
            Some(Value::String(s)) if s == "auto" => p.fill_underlay = None,
            Some(Value::Null) => p.fill_underlay = None,
            Some(Value::Array(a)) => {
                let mut m = 0;
                for x in a {
                    m |= x
                        .as_str()
                        .and_then(fill_underlay::parse)
                        .ok_or("fill_underlay items must be walk or rows")?;
                }
                p.fill_underlay = Some(m);
                p.underlay = None;
            }
            Some(_) => return Err("fill_underlay must be a list or \"auto\"".into()),
        }
        match args.get("satin_underlay") {
            None => {}
            Some(Value::String(s)) if s == "auto" => p.satin_underlay = None,
            Some(Value::Null) => p.satin_underlay = None,
            Some(Value::Array(a)) => {
                let mut m = 0;
                for x in a {
                    m |= x
                        .as_str()
                        .and_then(underlay::parse)
                        .ok_or("satin_underlay items must be center, contour or zigzag")?;
                }
                p.satin_underlay = Some(m);
                p.underlay = None;
            }
            Some(_) => return Err("satin_underlay must be a list or \"auto\"".into()),
        }
        match args.get("color") {
            None => {}
            Some(Value::Null) => color = paint,
            Some(Value::String(s)) => color = parse_hex(s).ok_or("color must look like #rrggbb")?,
            Some(_) => return Err("color must look like #rrggbb".into()),
        }
        // A cut, a stop or a join set by an agent: marked as its (the
        // lists show it as they show ZigZag's own), and the object's
        // block kept in the order it was listed, so what's sewn after it
        // is what the agent saw there (see `Studio::block_pin`). In a
        // batch: at its end, since its later steps name objects by where
        // they are.
        let commands = ["trim", "trim_before", "stop", "join"]
            .iter()
            .any(|k| args.get(*k).is_some());
        if commands {
            // (One the person set stays theirs, whatever's added to it.)
            let said = |q: &Params| {
                q.trim == Some(true)
                    || q.trim_before == Some(true)
                    || q.stop == Some(true)
                    || q.join.is_some()
            };
            let was = &ed.doc.shapes[i].params;
            let theirs = said(was) && was.agent_set != Some(true);
            p.agent_set = (said(&p) && !theirs).then_some(true);
        }
        let uid = ed.doc.shapes[i].uid;
        let listed = commands.then(|| self.sequence_order(ed));
        let pin = listed
            .as_ref()
            .filter(|_| !ed.batching)
            .map(|listed| ed.block_pin(listed, &[i]));
        let angle_was = ed.doc.shapes[i].params.fill_angle();
        let photo_to_manual = ed.doc.shapes[i].params.kind == Some(Kind::Photo)
            && ed.doc.shapes[i].photo.is_some()
            && p.kind == Some(Kind::Manual);
        self.structural(ed, |d| {
            let idx = if photo_to_manual {
                let k = d.photo_to_manual(i)?;
                // Preserve photo_to_manual's converted stroke/manual shape and
                // apply the non-photo settings requested in this call.
                let mut merged = d.shapes[k].params.clone();
                merged.thread = p.thread;
                merged.order = p.order;
                merged.via = p.via;
                merged.trim = p.trim;
                merged.trim_before = p.trim_before;
                merged.stop = p.stop;
                merged.join = p.join;
                merged.keep = p.keep;
                merged.agent_set = p.agent_set;
                merged.hide = p.hide;
                merged.lock = p.lock;
                d.shapes[k].params = merged;
                d.shapes[k].color = color;
                k
            } else {
                d.shapes[i].params = p;
                d.shapes[i].color = color;
                i
            };
            // (A line kept goes round with an angle set: see `turn_line`.)
            if !photo_to_manual && matches!(line, Line::Keep) && d.shapes[idx].params.fill_angle() != angle_was {
                d.turn_line(idx, angle_was);
            }
            if !photo_to_manual {
                match &line {
                    Line::Along(path) => crate::design::set_fill_line(&mut d.shapes[idx], Some(path)),
                    Line::Follow => {
                        d.follow_shape(&[idx])?;
                    }
                    Line::Shape(shape) => {
                        d.lay_rows(&[idx], *shape)?;
                    }
                    Line::Keep | Line::None => {}
                }
            }
            if lays {
                d.sync()?;
                d.lay_satin(idx, directions.as_deref(), breaks.as_deref())?;
            }
            if let Some(mm) = distance {
                d.set_around(&[idx], mm * 10.0)?;
            }
            if let Some(pin) = &pin {
                pin.apply(d);
            }
            Ok(())
        })
        .map_err(|e| format!("{e:#}"))?;
        // (Found by its uid, it's where it is after the pin's reorder
        // already: only without one is the pin asked where it went.)
        let found = ed.doc.shapes.iter().position(|s| s.uid == uid);
        let mut i = found.unwrap_or(i);
        if let Some(pin) = pin {
            if found.is_none() {
                i = pin.index_of(i);
            }
            self.sequence_listed = pin.uids;
        } else if let Some(listed) = listed {
            self.agent_pins.push(uid);
            if self.agent_pin_listed.is_none() {
                // (By uid: the indices are of the document as it was. And
                // the document's own order then, to tell at the end
                // whether the batch moved anything.)
                let uids = |v: &mut dyn Iterator<Item = usize>| -> Vec<usize> {
                    v.filter_map(|j| ed.doc.shapes.get(j).map(|s| s.uid)).collect()
                };
                self.agent_pin_listed = Some((
                    uids(&mut listed.iter().copied()),
                    uids(&mut (0..ed.doc.shapes.len())),
                ));
            }
        }
        self.replan_soon(ed);
        Ok(ToolResult::json(&self.object_json(ed, i)))
    }

    /// That `v` names object `i` in full, not by a part of its name: for
    /// deleting ("sun", deleted, would be "sunbeam" the second time).
    pub fn named_in_full(&self, ed: &Editor, v: Option<&Value>, i: usize) -> Result<(), String> {
        let Some(Value::String(asked)) = v else {
            return Ok(());
        };
        let name = &ed.names[i];
        let words = crate::svg::name_words(asked).join(" ");
        let same = |x: &str| x.eq_ignore_ascii_case(name);
        if same(asked) || same(&words) || ed.doc.shapes[i].id == *asked {
            Ok(())
        } else {
            Err(format!(
                "no object named '{asked}' (the nearest is '{name}': name it in full to delete it)"
            ))
        }
    }

    /// `set_object` with `objects`: the same change to each, one undo step.
    /// (As many as there are: a traced picture has hundreds of pieces.)
    pub fn set_objects(&mut self, ed: &mut Editor, args: &Value) -> ToolResult {
        let idx = match self.resolve_many(ed, args.get("objects")) {
            Ok(idx) => idx,
            Err(e) => return ToolResult::error(e),
        };
        let mut each = args.clone();
        if let Some(o) = each.as_object_mut() {
            o.remove("objects");
            o.remove("object");
            o.remove("terse");
        }
        let step = |i: usize| {
            let mut a = each.clone();
            a["object"] = json!(i);
            a
        };
        if ed.batching {
            // (In a batch already: its undo step, and its rollback.)
            for &i in &idx {
                let r = run_tool(&mut Core { ws: self, ed }, "set_object", &step(i));
                if r.is_error {
                    return r;
                }
            }
            return ToolResult::json(&json!({ "ok": true, "changed": idx.len() }));
        }
        let steps: Vec<Value> = idx
            .iter()
            .map(|&i| json!({ "tool": "set_object", "arguments": step(i) }))
            .collect();
        tool_batch(&mut Core { ws: self, ed }, &json!({ "steps": steps, "terse": true, "_each_object": true }))
    }

    /// `align_objects`: line objects up, or space them evenly.
    pub fn tool_align(&mut self, ed: &mut Editor, args: &Value) -> Result<ToolResult, String> {
        let mut idx = self.resolve_many(ed, args.get("objects"))?;
        ed.doc.expand_traces(&mut idx);
        let word = |k: &str| args.get(k).and_then(Value::as_str);
        let (align, distribute) = (word("align"), word("distribute"));
        if align.is_none() && distribute.is_none() {
            return Err("give `align` or `distribute`".into());
        }
        // One shift per element or live trace, even for a multi-path trace.
        let mut units: Vec<(Vec<usize>, crate::geom::Bounds)> = Vec::new();
        for &i in &idx {
            let s = &ed.doc.shapes[i];
            let b = shape_bounds(s);
            if b.is_empty() {
                continue;
            }
            match units
                .iter_mut()
                .find(|(u, _)| match ed.doc.trace_id(i) {
                    Some(id) => ed.doc.trace_id(u[0]) == Some(id),
                    None => !s.id.is_empty() && ed.doc.shapes[u[0]].id == s.id,
                })
            {
                Some((u, ub)) => {
                    u.push(i);
                    ub.add(b.min);
                    ub.add(b.max);
                }
                None => units.push((vec![i], b)),
            }
        }
        if units.is_empty() {
            return Err("those objects have no size".into());
        }
        let mut all = crate::geom::Bounds::empty();
        match word("to") {
            Some("hoop") => {
                let (hw, hh) = ed.doc.settings.hoop;
                all.add(P::new(-hw * 5.0, -hh * 5.0));
                all.add(P::new(hw * 5.0, hh * 5.0));
            }
            None | Some("objects") => units.iter().for_each(|(_, b)| {
                all.add(b.min);
                all.add(b.max);
            }),
            _ => return Err("to must be objects or hoop".into()),
        }
        let mut shift = vec![P::default(); units.len()];
        if let Some(a) = align {
            for (k, (_, b)) in units.iter().enumerate() {
                let c = b.center();
                shift[k] = match a {
                    "left" => P::new(all.min.x - b.min.x, 0.0),
                    "right" => P::new(all.max.x - b.max.x, 0.0),
                    "center" => P::new(all.center().x - c.x, 0.0),
                    "top" => P::new(0.0, all.min.y - b.min.y),
                    "bottom" => P::new(0.0, all.max.y - b.max.y),
                    "middle" => P::new(0.0, all.center().y - c.y),
                    _ => {
                        return Err(
                            "align must be left, center, right, top, middle or bottom".into()
                        );
                    }
                };
            }
        }
        if let Some(d) = distribute {
            let across = match d {
                "horizontal" => true,
                "vertical" => false,
                _ => return Err("distribute must be horizontal or vertical".into()),
            };
            if units.len() < 3 {
                return Err("distribute needs three or more objects".into());
            }
            let at = |b: &crate::geom::Bounds| if across { b.center().x } else { b.center().y };
            let mut order: Vec<usize> = (0..units.len()).collect();
            order.sort_by(|&a, &b| at(&units[a].1).total_cmp(&at(&units[b].1)));
            let (first, last) = (at(&units[order[0]].1), at(&units[order[order.len() - 1]].1));
            let step = (last - first) / (order.len() - 1) as f64;
            for (n, &k) in order.iter().enumerate() {
                let d = first + step * n as f64 - at(&units[k].1);
                if across {
                    shift[k].x += d;
                } else {
                    shift[k].y += d;
                }
            }
        }
        self.structural(ed, |d| {
            for ((u, _), by) in units.iter().zip(&shift) {
                if by.x != 0.0 || by.y != 0.0 {
                    d.transform(u, crate::geom::translation(*by))?;
                }
            }
            Ok(())
        })
        .map_err(|e| format!("{e:#}"))?;
        self.replan_soon(ed);
        ed.set_selection(&idx);
        Ok(ToolResult::json(&json!({
            "moved": idx.iter().map(|&i| json!({
                "name": ed.names.get(i),
                "center_mm": self.object_json(ed, i)["center_mm"],
            })).collect::<Vec<_>>()
        })))
    }

    /// `combine_shapes`: the Pathfinder.
    pub fn tool_combine(&mut self, ed: &mut Editor, args: &Value) -> Result<ToolResult, String> {
        use crate::document::Pathfinder;
        let idx = self.resolve_many(ed, args.get("objects"))?;
        let op = match args.get("op").and_then(Value::as_str) {
            None => Pathfinder::Unite,
            Some(id) => Pathfinder::by_id(id).ok_or(
                "op must be unite, minus_front, intersect, exclude, minus_back, divide, trim, merge, crop or outline",
            )?,
        };
        if idx.len() < op.min_objects() {
            return Err(format!("{} takes two or more shapes", op.id()));
        }
        let operands: Vec<Vec<usize>> = idx.iter().map(|&i| vec![i]).collect();
        let mut made = Vec::new();
        self.structural(ed, |d| {
            made = d.run_pathfinder(&operands, op)?;
            Ok(())
        })
        .map_err(|e| format!("{e:#}"))?;
        self.replan_soon(ed);
        ed.set_selection(&made);
        let objects: Vec<Value> = made.iter().map(|&i| self.object_json(ed, i)).collect();
        Ok(ToolResult::json(&match op.shape_op() {
            Some(_) => json!({ "added": objects }),
            None => json!({ "result": objects }),
        }))
    }

    /// The id of the group called `name` (its name as it's shown, or its
    /// id), among the groups objects show in.
    pub fn group_called(&self, ed: &Editor, name: &str) -> Result<String, String> {
        let mut ids: Vec<String> = Vec::new();
        for i in 0..ed.doc.shapes.len() {
            if let Some(g) = ed.shown_group(i)
                && !ids.contains(&g)
            {
                ids.push(g);
            }
        }
        let labels: Vec<String> = ids.iter().map(|g| ed.group_label(g)).collect();
        let found: Vec<&String> = match ids.iter().find(|g| *g == name) {
            Some(g) => vec![g],
            None => called(labels.iter().map(String::as_str), name.trim())
                .into_iter()
                .map(|i| &ids[i])
                .collect(),
        };
        match found.as_slice() {
            [g] => Ok((*g).clone()),
            [] => Err(format!(
                "no group called '{name}'. Groups: {}",
                if ids.is_empty() {
                    "none".to_string()
                } else {
                    labels.join(", ")
                }
            )),
            many => Err(format!(
                "{} groups are called '{name}': name the one by its id ({})",
                many.len(),
                many.iter().map(|g| g.as_str()).collect::<Vec<_>>().join(", ")
            )),
        }
    }

    /// group_objects: a group made of objects, or objects put into one.
    pub fn tool_group(&mut self, ed: &mut Editor, args: &Value) -> Result<ToolResult, String> {
        let idx = self.resolve_many(ed, args.get("objects"))?;
        let name = args.get("name").and_then(Value::as_str);
        let uids: Vec<usize> = idx.iter().map(|&i| ed.doc.shapes[i].uid).collect();
        let group = match args.get("into").and_then(Value::as_str) {
            Some(into) => {
                let id = self.group_called(ed, into)?;
                // Sewn with the group, after the last of it: listed with
                // it, not as a part of it somewhere else in the order.
                let last = ed
                    .group_members(&id)
                    .into_iter()
                    .filter(|m| !idx.contains(m))
                    .max();
                let before = last.and_then(|last| {
                    (last + 1..ed.doc.shapes.len())
                        .find(|i| !idx.contains(i))
                        .map(|i| ed.doc.shapes[i].uid)
                });
                let mut moved = false;
                self.structural(ed, |d| {
                    moved = d.regroup(&idx, Some(&id))?;
                    if !moved {
                        anyhow::bail!("they're in that group already");
                    }
                    if last.is_some() {
                        crate::editor::objects::reorder(d, &uids, before);
                    }
                    Ok(())
                })
                .map_err(|e| e.to_string())?;
                id
            }
            None => {
                if idx.len() < 2 {
                    return Err(
                        "a group is of two or more objects (or `into` a group there already)"
                            .into(),
                    );
                }
                let Some(name) = name.filter(|n| !n.trim().is_empty()) else {
                    return Err("give the group a `name` that says what it is".into());
                };
                // Sewn together, where the last of them is.
                let last = idx.iter().copied().max().unwrap_or(0);
                let before = (last + 1..ed.doc.shapes.len())
                    .find(|i| !idx.contains(i))
                    .map(|i| ed.doc.shapes[i].uid);
                let mut id = String::new();
                self.structural(ed, |d| {
                    let made = d.group(&idx)?;
                    id = d.rename_group(&made, name)?;
                    crate::editor::objects::reorder(d, &uids, before);
                    Ok(())
                })
                .map_err(|e| e.to_string())?;
                id
            }
        };
        self.replan_soon(ed);
        let members = ed.group_members(&group);
        Ok(ToolResult::text(format!(
            "The group '{}' has {} objects: {}.",
            ed.group_label(&group),
            members.len(),
            members
                .iter()
                .filter_map(|&i| ed.names.get(i).cloned())
                .collect::<Vec<_>>()
                .join(", ")
        )))
    }

    pub fn resolve_many(&self, ed: &Editor, v: Option<&Value>) -> Result<Vec<usize>, String> {
        match v {
            // (Everything, unless something is called that.)
            Some(Value::String(s))
                if s == "all" && !ed.doc.shapes.is_empty() && self.resolve(ed, v).is_err() =>
            {
                Ok((0..ed.doc.shapes.len()).collect())
            }
            Some(Value::Array(a)) if !a.is_empty() => {
                let mut out = Vec::new();
                for x in a {
                    let i = self.resolve(ed, Some(x))?;
                    if !out.contains(&i) {
                        out.push(i);
                    }
                }
                Ok(out)
            }
            Some(Value::Array(_)) => Err("`objects` is empty".into()),
            v => self.resolve(ed, v).map(|i| vec![i]),
        }
    }

    pub fn pair(args: &Value, k: &str) -> Result<Option<(f64, f64)>, String> {
        match args.get(k) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::Array(a)) if a.len() == 2 => match (a[0].as_f64(), a[1].as_f64()) {
                (Some(x), Some(y)) => Ok(Some((x, y))),
                _ => Err(format!("`{k}` must be [x, y] numbers")),
            },
            _ => Err(format!("`{k}` must be [x, y]")),
        }
    }

    pub fn tool_transform(&mut self, ed: &mut Editor, args: &Value) -> Result<ToolResult, String> {
        use crate::geom::{affine_mul, rotate_about, scale_about, translation};
        let idx = self.resolve_many(ed, args.get("objects"))?;
        ed.set_selection(&idx);
        let b = self.selection_bounds(ed);
        if b.is_empty() {
            return Err("those objects have no size".into());
        }
        let c = b.center();
        let num = |k: &str| {
            args.get(k)
                .and_then(Value::as_f64)
                .filter(|v| v.is_finite())
        };
        let (mut sx, mut sy) = (1.0, 1.0);
        if let Some(k) = num("scale") {
            if k <= 0.0 {
                return Err("scale must be positive".into());
            }
            (sx, sy) = (k, k);
        }
        for k in ["width_mm", "height_mm"] {
            if num(k).is_some_and(|v| v <= 0.0) {
                return Err(format!("{k} must be positive"));
            }
        }
        // (A line has no height to make 2 mm of: the scale would be
        // millions.)
        for (k, extent) in [("width_mm", b.width()), ("height_mm", b.height())] {
            if num(k).is_some() && extent < 0.01 {
                return Err(format!(
                    "these objects have no {} to resize: give the other side, or scale",
                    if k == "width_mm" { "width" } else { "height" }
                ));
            }
        }
        match (num("width_mm"), num("height_mm")) {
            (Some(w), Some(h)) => {
                (sx, sy) = (
                    w * 10.0 / b.width().max(1e-6),
                    h * 10.0 / b.height().max(1e-6),
                )
            }
            (Some(w), None) => {
                (sx, sy) = (
                    w * 10.0 / b.width().max(1e-6),
                    w * 10.0 / b.width().max(1e-6),
                )
            }
            (None, Some(h)) => {
                (sx, sy) = (
                    h * 10.0 / b.height().max(1e-6),
                    h * 10.0 / b.height().max(1e-6),
                )
            }
            _ => {}
        }
        let mut m = scale_about(c, sx, sy);
        match args.get("mirror").and_then(Value::as_str) {
            Some("horizontal") => m = affine_mul(scale_about(c, -1.0, 1.0), m),
            Some("vertical") => m = affine_mul(scale_about(c, 1.0, -1.0), m),
            Some(_) => return Err("mirror must be horizontal or vertical".into()),
            None => {}
        }
        if let Some(deg) = num("rotate_deg") {
            m = affine_mul(rotate_about(c, deg), m);
        }
        let shift = match (
            Self::pair(args, "move_to_mm")?,
            Self::pair(args, "move_by_mm")?,
        ) {
            (Some((x, y)), _) => P::new(x * 10.0, y * 10.0) - c,
            (None, Some((dx, dy))) => P::new(dx * 10.0, dy * 10.0),
            _ => P::default(),
        };
        m = affine_mul(translation(shift), m);
        if !self.transform_selected(ed, m, "Transformed") && m != crate::geom::IDENTITY {
            return Err(self.status.clone());
        }
        self.replan_soon(ed);
        let objs: Vec<Value> = ed
            .sel_indices()
            .iter()
            .map(|&i| self.object_json(ed, i))
            .collect();
        Ok(ToolResult::json(
            &json!({ "objects": objs, "design_problems": ed.issues.iter().filter(|x| x.shape.is_none()).map(|x| issue_json(x, &ed.names)).collect::<Vec<_>>() }),
        ))
    }

    pub fn tool_duplicate(&mut self, ed: &mut Editor, args: &Value) -> Result<ToolResult, String> {
        let idx = self.resolve_many(ed, args.get("objects"))?;
        // (Sewn last; or just after the originals, or just before them:
        // Paste in Front and in Back, of what's copied rather than of
        // the selection.)
        let front = match args.get("order").map(Value::as_str) {
            None | Some(Some("last")) => None,
            Some(Some("front")) => Some(true),
            Some(Some("back")) => Some(false),
            _ => return Err("`order` is \"last\", \"front\" or \"back\"".into()),
        };
        let beside = if front.is_some() { (0.0, 0.0) } else { (3.0, 3.0) };
        let (dx, dy) = Self::pair(args, "offset_mm")?.unwrap_or(beside);
        let mut new = Vec::new();
        self.structural(ed, |d| {
            let frags = d.copy(&idx)?;
            let place = front.map(|front| crate::editor::objects::paste_beside_of(d, &idx, front, &frags));
            new = d.paste(&frags, P::new(dx * 10.0, dy * 10.0))?;
            if let Some((before, group)) = &place {
                let uids: Vec<usize> = new.iter().map(|&i| d.shapes[i].uid).collect();
                if let Some(g) = group {
                    d.regroup(&new, Some(g))?;
                }
                crate::editor::objects::reorder(d, &uids, *before);
                new = (0..d.shapes.len())
                    .filter(|&i| uids.contains(&d.shapes[i].uid))
                    .collect();
            }
            Ok(())
        })
        .map_err(|e| format!("{e:#}"))?;
        self.replan_soon(ed);
        ed.set_selection(&new);
        Ok(ToolResult::json(
            &json!({ "added": new.iter().map(|&i| self.object_json(ed, i)).collect::<Vec<_>>() }),
        ))
    }

    pub fn tool_set_document(&mut self, ed: &mut Editor, args: &Value) -> Result<ToolResult, String> {
        let mut s = ed.doc.settings.clone();
        if let Some(f) = args.get("fabric") {
            let id = f.as_str().ok_or("fabric must be a string")?;
            crate::params::Fabric::by_id(id).ok_or(format!(
                "unknown fabric; use one of {}",
                FABRICS.iter().map(|f| f.id).collect::<Vec<_>>().join(", ")
            ))?;
            s.fabric = id.to_string();
        }
        if let Some(m) = args.get("machine") {
            let name = m.as_str().ok_or("machine must be a string")?;
            if name.trim().eq_ignore_ascii_case("none") {
                s.leave_machine();
            } else {
                let p = self.machines.named(name).ok_or(format!(
                    "unknown machine; use \"none\" or one of {} (see list_machines)",
                    self.machines
                        .all()
                        .map(|p| p.id.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                ))?;
                p.apply(&mut s, !ed.doc.shapes.is_empty());
            }
        }
        if let Some(v) = args.get("min_stitch_mm") {
            s.min_stitch_mm = v
                .as_f64()
                .filter(|m| crate::document::MIN_STITCH_MM.contains(m))
                .ok_or("min_stitch_mm must be from 0.1 to 1")?;
        }
        if args.get("narrow_satin_mm").is_some() {
            return Err("narrow_satin_mm isn't the design's any more: where the checks draw the line is the person's own, in Settings › Checks (get_document's check_limits_mm says what they are). Leave it to them.".into());
        }
        if let Some(v) = args.get("lock") {
            s.lock = crate::machine::profile::lock_from(v, s.lock).ok_or(
                "lock must have a style of back, triangle or none, and may have length_mm and count",
            )?;
        }
        if let Some(h) = args.get("hoop") {
            let id = h.as_str().ok_or("hoop must be a string")?;
            let hoop = crate::hoop::Hoop::parse(id).ok_or(format!(
                "hoop must be width by height in mm, each side 10 to 1000 (e.g. 150x220), and its shape after it if it isn't a rectangle (e.g. \"130x130 round\"); the standard hoops are {}",
                HOOPS.iter().map(|h| h.0).collect::<Vec<_>>().join(", ")
            ))?;
            s.set_hoop(hoop, None);
            // (A size alone, in a machine that has only a round one so big:
            // that one.)
            if !id.trim().contains(' ') {
                s.hoop_shape = None;
                if let Some(h) = s.machine.as_deref().and_then(|m| self.machines.find(m)).and_then(|p| p.hoop_of(s.hoop)) {
                    s.set_hoop_shape(h.shape);
                }
            }
        }
        if let Some(v) = args.get("remove_overlaps") {
            s.remove_overlaps = v.as_bool().ok_or("remove_overlaps must be true or false")?;
        }
        if let Some(v) = args.get("group_colors") {
            s.group_colors = v.as_bool().ok_or("group_colors must be true or false")?;
        }
        if let Some(v) = args.get("hat_order") {
            s.hat_order = v.as_bool().ok_or("hat_order must be true or false")?;
        }
        if let Some(v) = args.get("over_sewn") {
            s.over_sewn = v.as_bool().ok_or("over_sewn must be true or false")?;
        }
        if let Some(v) = args.get("connect_mm") {
            s.connect_mm = v
                .as_f64()
                .filter(|x| x.is_finite() && *x >= 0.0)
                .ok_or("connect_mm must be a number of millimeters")?
                .min(50.0);
        }
        if let Some(v) = args.get("blend_mm") {
            s.blend_mm = v
                .as_f64()
                .filter(|x| x.is_finite() && (0.0..=crate::document::BLEND_MM_MOST).contains(x))
                .ok_or("blend_mm must be from 0 to 15")?;
        }
        if let Some(v) = args.get("preview_color") {
            s.cloth = v
                .as_str()
                .and_then(parse_hex)
                .ok_or("preview_color must look like #rrggbb")?;
        }
        if let Some(v) = args.get("preview_fabric") {
            s.cloth_look = match v.as_str() {
                Some("none") => None,
                v => Some(
                    v.and_then(crate::cloth::Cloth::by_name)
                        .ok_or("preview_fabric must be none or one of the fabrics listed")?,
                ),
            };
        }
        let on = [
            ("over_sewn", s.over_sewn),
            ("connect_mm", s.connect_mm > 0.0),
            ("blend_mm", s.blend_mm > 0.0),
        ];
        let machine = args.get("machine").map(|_| s.machine.clone());
        self.structural(ed, |d| {
            d.settings = s;
            Ok(())
        })
        .map_err(|e| e.to_string())?;
        // (The machine is the app's: every tab's, and new documents'.)
        if let Some(m) = machine {
            if let Some(id) = &m {
                self.machines.adopt(id);
            }
            self.machines.current = m;
            self.machines.save();
        }
        // Who turned each trim setting on: the agent, or the person (a card
        // of choices applies the person's).
        let by_agent = !ed.person_choosing;
        let set = ed.agent_set.entry(self.window().tab).or_default();
        for (key, on) in on {
            if args.get(key).is_some() {
                if on && by_agent {
                    set.insert(key);
                } else {
                    set.remove(key);
                }
            }
        }
        self.replan_soon(ed);
        Ok(ToolResult::json(&self.design_json(ed)["document"]))
    }

    /// review_design: what the design costs to sew and what may not read
    /// clearly, with what to do about each, and the stitches at about
    /// their real size.
    pub fn tool_review_design(&mut self, ed: &mut Editor) -> Result<ToolResult, String> {
        use std::collections::HashMap;
        use crate::formats::perceptual_distance as delta;
        let d = &ed.design;
        let shapes = &ed.doc.shapes;
        let name = |i: usize| {
            ed.names
                .get(i)
                .cloned()
                .unwrap_or_else(|| format!("object {i}"))
        };
        let sewn = |i: usize| d.per_shape.get(i).copied().unwrap_or(0) > 0;
        // Trims, each put down to the object sewn after it.
        let mut by_object: HashMap<usize, usize> = HashMap::new();
        for (b, blk) in d.blocks.iter().enumerate() {
            for (r, run) in blk.runs.iter().enumerate() {
                if !run.trim_before {
                    continue;
                }
                if let Some(&(_, si)) = d
                    .stitch_shapes
                    .get(b)
                    .and_then(|x| x.get(r))
                    .and_then(|x| x.first())
                {
                    *by_object.entry(si).or_default() += 1;
                }
            }
        }
        let trims = d.trim_count();
        let mut worst: Vec<(usize, usize)> = by_object.into_iter().collect();
        worst.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        let trims_by_object: Vec<Value> = worst
            .iter()
            .take(12)
            .map(|&(i, n)| json!({ "object": name(i), "trims": n }))
            .collect();
        // Threads sewn in more than one block: a thread change each time.
        let mut blocks_of: Vec<([u8; 3], usize)> = Vec::new();
        for blk in &d.blocks {
            match blocks_of.iter_mut().find(|(c, _)| *c == blk.color) {
                Some(x) => x.1 += 1,
                None => blocks_of.push((blk.color, 1)),
            }
        }
        let repeated: Vec<Value> = blocks_of
            .iter()
            .filter(|x| x.1 > 1)
            .map(|&(c, n)| json!({ "thread": hex(c), "blocks": n }))
            .collect();
        let bounds: Vec<crate::geom::Bounds> = shapes.iter().map(shape_bounds).collect();
        // Pieces too small to read, or to sew well.
        let small: Vec<Value> = (0..shapes.len())
            .filter(|&i| sewn(i))
            .filter_map(|i| {
                let b = bounds[i];
                let big = b.width().max(b.height()) / 10.0;
                (big < 1.5).then(|| {
                    json!({ "object": name(i), "kind": kind_name(shapes[i].params.kind.unwrap_or(Kind::Fill)), "size_mm": mm(big) })
                })
            })
            .take(20)
            .collect();
        // Threads too close to the fabric, and touching objects in threads
        // too alike to tell apart.
        // (Only a thread with something sewn straight on the fabric: one
        // that's all on top of a fill sewn before it shows against that.)
        let cloth = ed.doc.settings.cloth;
        let mut place = vec![usize::MAX; shapes.len()];
        for (n, &i) in d.sew_order.iter().enumerate() {
            if let Some(p) = place.get_mut(i) {
                *p = n;
            }
        }
        let (bounds, place) = (&bounds, &place);
        let on_fabric = |c: [u8; 3]| {
            let pos = |i: usize| place[i];
            (0..shapes.len())
                .filter(|&i| sewn(i) && shapes[i].color == c)
                .any(|i| {
                    let b = bounds[i];
                    !(0..shapes.len()).any(|j| {
                        j != i
                            && sewn(j)
                            && matches!(shapes[j].geometry, Geometry::Fill { .. })
                            && shapes[j].color != c
                            && pos(j) < pos(i)
                            && {
                                let u = bounds[j];
                                u.min.x <= b.min.x
                                    && u.min.y <= b.min.y
                                    && u.max.x >= b.max.x
                                    && u.max.y >= b.max.y
                            }
                    })
                })
        };
        let faint: Vec<Value> = blocks_of
            .iter()
            .filter(|(c, _)| delta(*c, cloth) < 12.0 && on_fabric(*c))
            .map(|&(c, _)| json!({ "thread": hex(c), "fabric": hex(cloth), "difference": mm(delta(c, cloth)) }))
            .collect();
        let mut alike: Vec<Value> = Vec::new();
        let mut seen: Vec<([u8; 3], [u8; 3])> = Vec::new();
        let mut apart: std::collections::HashMap<([u8; 3], [u8; 3]), f64> = Default::default();
        let near = |a: &crate::geom::Bounds, b: &crate::geom::Bounds| {
            a.min.x <= b.max.x + 5.0
                && b.min.x <= a.max.x + 5.0
                && a.min.y <= b.max.y + 5.0
                && b.min.y <= a.max.y + 5.0
        };
        let live: Vec<usize> = (0..shapes.len()).filter(|&i| sewn(i)).collect();
        for (k, &i) in live.iter().enumerate() {
            for &j in &live[k + 1..] {
                let (a, b) = (shapes[i].color, shapes[j].color);
                if a == b || seen.contains(&(a, b)) || seen.contains(&(b, a)) {
                    continue;
                }
                // (How alike two threads are is worked out once a pair.)
                let pair = if a < b { (a, b) } else { (b, a) };
                let dist = *apart.entry(pair).or_insert_with(|| delta(a, b));
                if dist < 6.0 && near(&bounds[i], &bounds[j]) {
                    seen.push((a, b));
                    alike.push(json!({ "objects": [name(i), name(j)], "threads": [hex(a), hex(b)], "difference": mm(dist) }));
                }
            }
        }
        let bridges = self.bridges_in_view_with(ed, bounds, place);
        // The settings that are the person's to choose (they can show on
        // the fabric), tried on copies: what each would save.
        let what_ifs = self.trim_what_ifs(ed, trims);
        let (stitch_types, fill_angles) = self.stitch_suggestions(ed);
        let (underlay_off, too_open, same_direction, common_angle) =
            self.sewing_basics_with(ed, bounds, place);
        let (outline_only, border, small_lettering, underlay_mismatch, lines_on_ground, stray_loops) =
            self.finishing_checks_with(ed, bounds, place);
        let count = |l: Level| ed.issues.iter().filter(|x| x.level == l).count();
        // Everything the Issues button counts, notes too (holes, piled
        // thread, covered objects are notes): the person sees them all.
        let problems: Vec<Value> = ed.issues
            .iter()
            .map(|x| issue_json(x, &ed.names))
            .collect();
        // What to do: the sewing itself first (what an embroiderer looks at
        // before anything else), then what it costs.
        let mut findings: Vec<String> = Vec::new();
        // (The trim settings the agent turned on itself; the rest are the
        // person's, and stay as they are.)
        let mine = |k: &str| ed.agent_set.get(&self.window().tab).is_some_and(|s| s.contains(k));
        if !underlay_off.is_empty() {
            findings.push(format!(
                "{} object(s) sew with no underlay where they need it (underlay_off). Underlay holds the cloth still and lifts the top stitches: without it a fill sinks, puckers the cloth and shows it between its rows, and a wide satin's edges go ragged. Put it back (set_object with each one's fix); turn underlay off only on a fleck too small for it.",
                underlay_off.len()
            ));
        }
        if !too_open.is_empty() {
            findings.push(format!(
                "{} object(s) sew their rows further apart than the fabric's usual (too_open): the cloth shows between them, so they read as stripes or outlines rather than filled in. Set them back to the usual (set_object spacing_mm null). A lighter look is a different stitch type or a thread a shade off, never open rows. (Only a ground, a background fill other pieces sit on, may be sewn lighter, and only on cloth close to its thread's color: up to twice the usual spacing, still with underlay.)",
                too_open.len()
            ));
        }
        if !same_direction.is_empty() || common_angle.is_some() {
            let most = common_angle
                .map(|(a, n, of)| format!(" {n} of the {of} fills run at {a}°;"))
                .unwrap_or_default();
            findings.push(format!(
                "Fills running the same way pull the same way:{most} {} sit on a fill at its own angle (same_direction). Rows that run on from the rows beside them add their pull together, which puckers the cloth and gaps the edges, and the shapes don't stand apart. Give each piece its own direction: along its length where it has one (fill_angles), and at least 30° from what it sits on or touches; a background ground at a different angle from everything on it.",
                same_direction.len()
            ));
        }
        if !underlay_mismatch.is_empty() {
            findings.push(format!(
                "{} satin(s) have underlay set by hand that doesn't suit their width (underlay_mismatch): set them back to auto (set_object satin_underlay \"auto\"), which puts none under 1.5 mm, a center walk up to 4 mm and an edge walk with zigzag above.",
                underlay_mismatch.len()
            ));
        }
        if !outline_only.is_empty() {
            findings.push(format!(
                "{} shape(s) are sewn only round their edge with nothing filling them (outline_only): they read as empty outlines. Look at each close up; fill the ones meant to be solid (set_object kind fill), and leave rings, frames and line drawings.",
                outline_only.len()
            ));
        }
        if !lines_on_ground.is_empty() {
            findings.push(format!(
                "{} line(s) are sewn across the background ground over nothing else (lines_on_ground). Keep a ground plain: delete each one that isn't part of the picture; if one is meant (a road, a horizon), keep it and say so in your summary.",
                lines_on_ground.len()
            ));
        }
        if !stray_loops.is_empty() {
            findings.push(format!(
                "{} small shape(s) sit inside another color sewn only as a loop of running stitch (stray_loops): usually specks the trace left. Look at each close up; delete the stray ones, and sew the ones that are real details as fill.",
                stray_loops.len()
            ));
        }
        if let Some(b) = &border {
            findings.push(format!(
                "The patch border {}: {}.",
                b["object"].as_str().unwrap_or(""),
                b["why"].as_str().unwrap_or("")
            ));
        }
        if !small_lettering.is_empty() {
            findings.push(format!(
                "{} lettering object(s) are too small to read in thread (small_lettering, each with its tallest letter): make them bigger, or fewer words larger. Lettering is the person's message, so if it can't grow, ask them what to do with offer_choices.",
                small_lettering.len()
            ));
        }
        if ed.doc.settings.over_sewn {
            findings.push(if mine("over_sewn") {
                "You turned Sew over fill on: where an object's thread can't get from one part to the next out of sight it runs across finished fill, and those lines show on top of it and clutter it. Turn it off (set_document over_sewn false) unless the person asks for it: a trim is cheaper than a line across the work.".to_string()
            } else {
                "Sew over fill is on, as the person set it: the lines its thread leaves across finished fill are their trade-off for fewer trims. Leave it, and say what it costs in your summary.".to_string()
            });
        }
        if trims > 0 {
            let top: Vec<String> = worst
                .iter()
                .take(4)
                .map(|&(i, n)| format!("{} ({n})", name(i)))
                .collect();
            findings.push(format!(
                "{trims} trims (besides {} thread changes); most before {}. Each separate piece of a color is a trim: delete specks and stray bits, or join pieces that should be one shape. Don't take out shading, highlights or features for it.",
                d.blocks.len().saturating_sub(1),
                top.join(", ")
            ));
        }
        // The setting that saves the most and doesn't show: set it. Those
        // that save more but show are the person's to choose.
        // (Never sewing over fill: its thread lies across finished stitching,
        // which an embroiderer sees as clutter even in its own color.)
        let hidden = what_ifs
            .iter()
            .filter(|w| w["shows"] == false && w["set_document"].get("over_sewn").is_none())
            .max_by_key(|w| w["saves"].as_u64().unwrap_or(0));
        if let Some(h) = hidden {
            findings.push(format!(
                "{} would bring trims from {trims} to {} without a line of thread showing: its travel ({} mm) lies over stitching of its own color, where it reads as texture. Set it (set_document {}), and say so in your summary.",
                h["change"].as_str().unwrap_or(""),
                h["trims"],
                h["thread_in_view_mm"],
                h["set_document"]
            ));
        }
        // (Asked about only when it's worth the person's while: five
        // fewer stops to cut the thread, or a tenth of them.)
        let worth = |w: &Value| {
            let saves = w["saves"].as_u64().unwrap_or(0) as usize;
            saves >= 5 || saves * 10 >= trims.max(1)
        };
        let showing: Vec<String> = what_ifs
            .iter()
            .filter(|w| w["shows"] != false && worth(w))
            .filter(|w| hidden.is_none_or(|h| w["trims"].as_u64() < h["trims"].as_u64()))
            .map(|w| {
                format!(
                    "{}: {} trims, with about {} mm of thread lying on another color",
                    w["change"].as_str().unwrap_or(""),
                    w["trims"],
                    w["on_another_color_mm"]
                )
            })
            .collect();
        if !showing.is_empty() {
            findings.push(format!(
                "Settings that would save more trims show in the stitching ({}). Those are the person's to choose: offer them with offer_choices (each choice's steps: set_document with its set_document), saying in plain words what they'd see and what it means for sewing (the machine stops to cut the thread fewer times, so it sews faster, but some short lines of thread show).",
                showing.join("; ")
            ));
        }
        if !repeated.is_empty() {
            findings.push(format!(
                "{} thread(s) sewn in more than one block, a thread change each time: group_colors joins them where nothing between has to sit on top.",
                repeated.len()
            ));
        }
        if !stitch_types.is_empty() {
            findings.push(format!(
                "{} object(s) may sew better as another stitch type (stitch_types, with why): change one with set_object kind, look at it close up with render_preview, and keep it if it reads better.",
                stitch_types.len()
            ));
        }
        if !fill_angles.is_empty() {
            findings.push(format!(
                "{} fill(s) would read with more flow or dimension at another angle (fill_angles: each with the angle to try and why): set_object angle, look at the stitches close up, and keep what reads better.",
                fill_angles.len()
            ));
        }
        if !small.is_empty() {
            findings.push(format!(
                "{} piece(s) under 1.5 mm: fine as running-stitch details (eyes, claws); a filled piece that small won't read, so make it bigger, sew it as run, or delete it if it's a stray bit.",
                small.len()
            ));
        }
        if bridges > 0 {
            findings.push(if mine("connect_mm") {
                format!("{bridges} gap(s) you had sewn across (connect_mm) show on what they cross. Set connect_mm back to 0, or to what saves trims without showing (what_ifs), unless the person asks for it.")
            } else {
                format!("{bridges} gap(s) are sewn across where the thread shows (connect_mm, the person's setting). That's their trade-off: leave it, and say what it costs in your summary.")
            });
        }
        if !faint.is_empty() {
            findings.push("A thread is close to the fabric's color and will barely show: use a lighter or darker shade, or an outline.".into());
        }
        if !alike.is_empty() {
            findings.push("Touching objects in threads too alike to tell apart: make them one thread, or set them further apart in shade.".into());
        }
        if !ed.issues.is_empty() {
            findings.push(format!(
                "The Issues button shows the person {} issue(s): {} error(s), {} warning(s), {} note(s) (each in problems, with its object). Call fix_issues first: it fixes what needs no judgement in one step and returns what's left. Then fix the errors and warnings you can. Tiny stitches one after another break the thread: set_document min_stitch_mm back to 0.3 (the usual) joins them into longer ones (or, where one small or narrow object makes them all, make it bigger, or a run). Fix the notes that are about the sewing: needle holes bunched in one spot, thread piled thick, an object covered so it won't sew, thread crossing stitching already sewn. Notes that only say what the planner did (a wide satin split), or come from a trim setting the person chose (Sew over fill, Connect, Blend), can stay. If a fix doesn't work, or only swaps one issue for another, undo it and leave that issue: try twice at most. Run review_design once more after your fixes, then finish, and say in your summary which issues are left and why.",
                ed.issues.len(),
                count(Level::Error),
                count(Level::Warning),
                count(Level::Info)
            ));
        }
        if findings.is_empty() {
            findings.push("Nothing to fix: it should sew cleanly and read well.".into());
        }
        let total = d.stitch_count();
        let b = d.bounds();
        let report = json!({
            "findings": findings,
            "cost": {
                "threads": blocks_of.len(),
                "thread_changes": d.blocks.len().saturating_sub(1),
                "trims": trims,
                "stitches": total,
                "minutes": (total as f64 / SPM).ceil(),
            },
            "trims_by_object": trims_by_object,
            "what_ifs": what_ifs,
            "stitch_types": stitch_types,
            "fill_angles": fill_angles,
            "underlay_off": underlay_off,
            "too_open": too_open,
            "same_direction": same_direction,
            "underlay_mismatch": underlay_mismatch,
            "outline_only": outline_only,
            "patch_border": border,
            "small_lettering": small_lettering,
            "lines_on_ground": lines_on_ground,
            "stray_loops": stray_loops,
            "threads_in_more_than_one_block": repeated,
            "small_pieces": small,
            "gaps_sewn_in_view": bridges,
            "threads_close_to_fabric": faint,
            "touching_threads_alike": alike,
            "problems": problems,
            "picture": if b.width() / 10.0 / 25.4 * 96.0 >= 200.0 {
                "the stitches at about their real size on a screen (96 pixels an inch): does it still read?".to_string()
            } else {
                format!(
                    "the stitches, drawn about {:.1} times their real size (the design is small): at its real size it's that much harder to read.",
                    200.0 / (b.width() / 10.0 / 25.4 * 96.0).max(1.0)
                )
            },
        });
        // (At 96 per inch; a small design is drawn no smaller than 200 px.)
        let px = ((b.width() / 10.0) / 25.4 * 96.0).round().max(1.0) as u64;
        let mut out = ToolResult::json(&report);
        if total > 0
            && let Ok(r) = self.tool_render(ed, &json!({ "width_px": px, "show_jumps": false }))
        {
            out.content.extend(
                r.content
                    .into_iter()
                    .filter(|c| matches!(c, Content::Image(_))),
            );
        }
        Ok(out)
    }

    /// offer_choices: a card of optional changes in the chat, for the
    /// person to pick from (see `Studio::apply_choices`).
    /// A step with its objects given by name instead of by number, where
    /// just one object has the name.
    pub fn pinned(&self, ed: &Editor, step: &Value) -> Value {
        let mut step = step.clone();
        let name = |v: &Value| -> Option<Value> {
            let i = v.as_u64()? as usize;
            let n = ed.names.get(i)?;
            (ed.names.iter().filter(|x| *x == n).count() == 1).then(|| json!(n))
        };
        if let Some(a) = step.get_mut("arguments").and_then(Value::as_object_mut) {
            for key in ["object", "objects"] {
                match a.get_mut(key) {
                    Some(Value::Array(list)) => {
                        for v in list.iter_mut() {
                            if let Some(n) = name(v) {
                                *v = n;
                            }
                        }
                    }
                    Some(v) => {
                        if let Some(n) = name(v) {
                            *v = n;
                        }
                    }
                    None => {}
                }
            }
        }
        step
    }

    /// review_design's stitch-type pass: objects that may sew better as
    /// another type (a band filled that a satin column would sew cleaner, a
    /// satin too wide to hold), and fill angles for flow and dimension. A
    /// filled shape's width is taken as twice its area over its outline's
    /// length (a long thin shape's width), island by island, so a curved or
    /// diagonal band counts as the band it is.
    ///
    /// Angles: a fill with a clear length (its outline's principal axis at
    /// least 1.6 times its cross axis) is suggested rows along it (flow, as
    /// a digitizer lays stitches down a limb); then touching fills still
    /// within 20° of each other are set 45° apart (dimension: each catches
    /// the light its own way), turning the one without a length of its own,
    /// else the smaller. Only a change of 15° or more is suggested.
    pub fn stitch_suggestions(&self, ed: &Editor) -> (Vec<Value>, Vec<Value>) {
        let shapes = &ed.doc.shapes;
        let sewn = |i: usize| ed.design.per_shape.get(i).copied().unwrap_or(0) > 0;
        let name = |i: usize| ed.names.get(i).cloned().unwrap_or_default();
        let mut types = Vec::new();
        // The fills: (index, area, bounds, angle now, its length's angle).
        let mut fills: Vec<(usize, f64, crate::geom::Bounds, f64, Option<f64>)> = Vec::new();
        for i in (0..shapes.len()).filter(|&i| sewn(i)) {
            let s = &shapes[i];
            if s.stitches.is_some() {
                continue;
            }
            let Geometry::Fill { rings, rule } = &s.geometry else {
                continue;
            };
            let kind = s.params.kind.unwrap_or(Kind::Fill);
            let (mut area, mut outline) = (0.0, 0.0);
            let comps = crate::stitch::satin::components(rings, *rule);
            let one_piece = comps.len() == 1;
            for c in comps {
                for (k, r) in c.iter().enumerate() {
                    let a = crate::boolean::ring_area(r);
                    area += if k == 0 { a } else { -a };
                    outline += crate::geom::polyline_length(r)
                        + r.last().zip(r.first()).map_or(0.0, |(a, b)| a.dist(*b));
                }
            }
            if area <= 0.0 || outline <= 0.0 {
                continue;
            }
            let width = 2.0 * area / outline / 10.0;
            let b = shape_bounds(s);
            let long = b.width().max(b.height()) / 10.0;
            // (A narrow average isn't enough: a lobed flower or leaf has a
            // long outline for its area too. A band is gone once shrunk by
            // a little over half its width; a broad shape keeps a core.)
            let band = (1.0..=4.0).contains(&width)
                && long >= 4.0 * width
                && {
                    let core: f64 = crate::boolean::offset(rings, *rule, -0.6 * width * 10.0)
                        .iter()
                        .map(|r| crate::boolean::ring_area(r))
                        .sum();
                    core.abs() < 0.05 * area
                };
            match kind {
                // (A band: no wider than a satin sews well, and long for
                // its width; not a broad piece with a long outline.)
                Kind::Fill if band => {
                    types.push(json!({
                        "object": name(i), "now": "fill", "suggest": "satin", "width_mm": mm(width),
                        "why": format!("about {width:.1} mm wide: a satin column sews a band this narrow cleaner than rows of fill, with a sheen that reads at a distance"),
                    }));
                }
                Kind::Satin if s.params.border != Some(true) && width > 7.0 => {
                    types.push(json!({
                        "object": name(i), "now": "satin", "suggest": "fill", "width_mm": mm(width),
                        "why": format!("about {width:.1} mm wide: satin stitches that long sit loose and snag"),
                    }));
                }
                _ => {}
            }
            // (A band goes to satin, whose stitches run across it anyway.)
            if kind == Kind::Fill && !band {
                let length = one_piece.then(|| principal_axis(rings)).flatten();
                fills.push((
                    i,
                    area,
                    b,
                    crate::editor::objects::normalize_angle(s.params.fill_angle()),
                    length.filter(|&(_, elong)| elong >= 1.6).map(|(a, _)| a),
                ));
            }
        }
        let apart = |a: f64, b: f64| {
            let d = (a - b).abs() % 180.0;
            d.min(180.0 - d)
        };
        // Flow first; then dimension, in sewing order.
        let mut want: Vec<(f64, &'static str, Option<usize>)> = fills
            .iter()
            .map(|f| match f.4 {
                Some(a) => (a, "flow", None),
                None => (f.3, "", None),
            })
            .collect();
        let touch = |a: &crate::geom::Bounds, b: &crate::geom::Bounds| {
            a.min.x <= b.max.x + 5.0
                && b.min.x <= a.max.x + 5.0
                && a.min.y <= b.max.y + 5.0
                && b.min.y <= a.max.y + 5.0
        };
        for x in 0..fills.len() {
            for y in x + 1..fills.len() {
                if !touch(&fills[x].2, &fills[y].2) || apart(want[x].0, want[y].0) >= 20.0 {
                    continue;
                }
                // The one without a length of its own turns; else the smaller.
                let (turn, keep) = match (fills[x].4.is_some(), fills[y].4.is_some()) {
                    (true, true) => continue,
                    (true, false) => (y, x),
                    (false, true) => (x, y),
                    (false, false) if fills[x].1 < fills[y].1 => (x, y),
                    _ => (y, x),
                };
                want[turn] = (
                    crate::editor::objects::normalize_angle(want[keep].0 + 45.0),
                    "dimension",
                    Some(fills[keep].0),
                );
            }
        }
        let angles: Vec<Value> = fills
            .iter()
            .zip(&want)
            .filter(|(f, w)| apart(f.3, w.0) >= 15.0)
            .map(|(f, &(a, why, by))| {
                let why = match (why, by) {
                    ("flow", _) => "flow: rows along its length, as stitches follow a form".to_string(),
                    (_, Some(j)) => format!("dimension: set apart from {}, so each catches the light its own way", name(j)),
                    _ => String::new(),
                };
                json!({ "object": name(f.0), "angle_now": f.3.round(), "suggest": a.round(), "why": why })
            })
            .take(30)
            .collect();
        types.truncate(20);
        (types, angles)
    }

    /// What an embroiderer checks first, before looks or cost: underlay
    /// under what needs it, rows close enough to cover the cloth, and fills
    /// that don't all pull the same way. (underlay_off, too_open,
    /// same_direction, and the angle most fills share when most do.)
    pub fn sewing_basics(&self, ed: &Editor) -> (Vec<Value>, Vec<Value>, Vec<Value>, Option<(f64, usize, usize)>) {
        let shapes = &ed.doc.shapes;
        let mut place = vec![usize::MAX; shapes.len()];
        for (n, &i) in ed.design.sew_order.iter().enumerate() {
            if let Some(p) = place.get_mut(i) {
                *p = n;
            }
        }
        let bounds: Vec<crate::geom::Bounds> = shapes.iter().map(shape_bounds).collect();
        self.sewing_basics_with(ed, &bounds, &place)
    }

    fn sewing_basics_with(
        &self,
        ed: &Editor,
        bounds: &[crate::geom::Bounds],
        place: &[usize],
    ) -> (Vec<Value>, Vec<Value>, Vec<Value>, Option<(f64, usize, usize)>) {
        let shapes = &ed.doc.shapes;
        let f = ed.doc.settings.fabric();
        let d = &ed.design;
        let sewn = |i: usize| d.per_shape.get(i).copied().unwrap_or(0) > 0;
        let name = |i: usize| ed.names.get(i).cloned().unwrap_or_default();
        let apart = |a: f64, b: f64| {
            let d = (a - b).abs() % 180.0;
            d.min(180.0 - d)
        };
        let is_fill = |i: usize| {
            sewn(i)
                && matches!(shapes[i].geometry, Geometry::Fill { .. })
                && shapes[i].params.kind.unwrap_or(Kind::Fill) == Kind::Fill
        };
        let fills: Vec<usize> = (0..shapes.len()).filter(|&i| is_fill(i)).collect();
        // The fill sewn before `i` whose outline holds it, nearest first.
        let under = |i: usize| {
            let b = bounds[i];
            fills
                .iter()
                .copied()
                .filter(|&j| {
                    j != i && place[j] < place[i] && {
                        let u = bounds[j];
                        u.min.x <= b.min.x && u.min.y <= b.min.y && u.max.x >= b.max.x && u.max.y >= b.max.y
                    }
                })
                .max_by_key(|&j| place[j])
        };
        // A ground: a fill three or more others are sewn on. It may be
        // sewn lighter (a patch's background is), but not without underlay.
        let mut on = vec![0usize; shapes.len()];
        for &i in &fills {
            if let Some(j) = under(i) {
                on[j] += 1;
            }
        }
        let (mut underlay_off, mut too_open) = (Vec::new(), Vec::new());
        for i in (0..shapes.len()).filter(|&i| sewn(i)) {
            let s = &shapes[i];
            let p = &s.params;
            // (Its narrower side, mm: a fleck under 3 mm can go without.)
            let small = bounds[i].width().min(bounds[i].height()) / 10.0;
            match p.kind.unwrap_or(Kind::Fill) {
                Kind::Fill if is_fill(i) => {
                    let none = !p.underlay_on() || p.fill_underlay == Some(0);
                    if none && small >= 3.0 {
                        underlay_off.push(json!({
                            "object": name(i), "kind": "fill",
                            "fix": { "underlay": true, "fill_underlay": "auto" },
                            "why": "a fill with no underlay sinks into the cloth, puckers it and shows it between its rows",
                        }));
                    }
                    let (s_now, s_std) = (p.fill_spacing(&f), f.fill_spacing);
                    // (Lighter only where the cloth between its rows is close
                    // to its thread: navy rows on cream read as stripes.)
                    let blends = crate::formats::perceptual_distance(s.color, ed.doc.settings.cloth) < 20.0;
                    let light = if on[i] >= 3 && blends { 2.0 } else { 1.5 };
                    if s_now > s_std * light {
                        too_open.push(json!({
                            "object": name(i), "kind": "fill", "spacing_mm": mm(s_now), "usual_mm": mm(s_std),
                            "fix": { "spacing_mm": null },
                            "why": "rows this far apart leave the cloth showing between them: it reads as stripes, not filled in",
                        }));
                    }
                }
                Kind::Satin if !s.is_stitched_area() => {
                    let w = crate::editor::objects::mean_satin_width(s);
                    if w >= f.satin_underlay_from.max(1.5) && p.satin_underlay_for(&f, w) == 0 {
                        underlay_off.push(json!({
                            "object": name(i), "kind": "satin", "width_mm": mm(w),
                            "fix": { "underlay": true, "satin_underlay": "auto" },
                            "why": "a satin this wide with no underlay sinks, and its edges pull in ragged",
                        }));
                    }
                    let (s_now, s_std) = (p.satin_spacing(&f), f.satin_spacing);
                    if s_now > s_std * 1.3 {
                        too_open.push(json!({
                            "object": name(i), "kind": "satin", "spacing_mm": mm(s_now), "usual_mm": mm(s_std),
                            "fix": { "spacing_mm": null },
                            "why": "stitches this far apart leave the cloth showing through the column",
                        }));
                    }
                }
                _ => {}
            }
        }
        // Fills sewn on (or cut into) a fill sewn before them, at its
        // angle: their rows run on from its rows, so the pull of both adds
        // up along one line and the edge between them doesn't read.
        let angle = |i: usize| crate::editor::objects::normalize_angle(shapes[i].params.fill_angle());
        let mut same_direction = Vec::new();
        for &i in &fills {
            if let Some(j) = under(i)
                && apart(angle(i), angle(j)) < 20.0
            {
                // Along its length where that's well off the ground's;
                // else 45° off it, turning one way and the next the other,
                // so the pieces on it don't all end up parallel again.
                let along = match &shapes[i].geometry {
                    Geometry::Fill { rings, .. } => principal_axis(rings)
                        .filter(|&(a, elong)| elong >= 1.6 && apart(a, angle(j)) >= 30.0)
                        .map(|(a, _)| a),
                    _ => None,
                };
                let turn = if same_direction.len() % 2 == 0 { 45.0 } else { -45.0 };
                let suggest = along.unwrap_or(angle(j) + turn);
                same_direction.push(json!({
                    "object": name(i), "angle_now": angle(i).round(), "sits_on": name(j), "its_angle": angle(j).round(),
                    "suggest": crate::editor::objects::normalize_angle(suggest).round(),
                    "why": "its rows run the same way as the fill it sits on, so their pull adds up and the edge between them doesn't read: turn it at least 30° from it, along its length where it has one",
                }));
            }
        }
        // Most of the fills at one angle (usually the 0° they start at).
        let mut common = None;
        if fills.len() >= 5 {
            let best = fills
                .iter()
                .map(|&i| {
                    let a = angle(i);
                    (a, fills.iter().filter(|&&j| apart(a, angle(j)) < 10.0).count())
                })
                .max_by_key(|x| x.1);
            if let Some((a, n)) = best
                && n * 10 >= fills.len() * 6
            {
                common = Some((a.round(), n, fills.len()));
            }
        }
        same_direction.truncate(30);
        underlay_off.truncate(30);
        too_open.truncate(30);
        (underlay_off, too_open, same_direction, common)
    }

    /// The rest of an embroiderer's checklist: shapes sewn only as an
    /// outline with nothing filling them, a patch border that isn't sewn
    /// last (or is too narrow to hold the edge), lettering too small to
    /// read in thread, and satin underlay set by hand that doesn't suit
    /// the column's width.
    pub fn finishing_checks(&self, ed: &Editor) -> (Vec<Value>, Option<Value>, Vec<Value>, Vec<Value>, Vec<Value>, Vec<Value>) {
        let shapes = &ed.doc.shapes;
        let mut place = vec![usize::MAX; shapes.len()];
        for (n, &i) in ed.design.sew_order.iter().enumerate() {
            if let Some(p) = place.get_mut(i) {
                *p = n;
            }
        }
        let bounds: Vec<crate::geom::Bounds> = shapes.iter().map(shape_bounds).collect();
        self.finishing_checks_with(ed, &bounds, &place)
    }

    fn finishing_checks_with(
        &self,
        ed: &Editor,
        bounds: &[crate::geom::Bounds],
        place: &[usize],
    ) -> (Vec<Value>, Option<Value>, Vec<Value>, Vec<Value>, Vec<Value>, Vec<Value>) {
        let shapes = &ed.doc.shapes;
        let d = &ed.design;
        let f = ed.doc.settings.fabric();
        let sewn = |i: usize| d.per_shape.get(i).copied().unwrap_or(0) > 0;
        let name = |i: usize| ed.names.get(i).cloned().unwrap_or_default();
        let area = |b: &crate::geom::Bounds| b.width().max(0.0) * b.height().max(0.0);
        let live: Vec<usize> = (0..shapes.len()).filter(|&i| sewn(i)).collect();
        let text = |i: usize| ed.doc.lettering(i).is_some() || ed.doc.records_text(i);
        let kind = |i: usize| shapes[i].params.kind.unwrap_or(Kind::Fill);
        // Sewn as a solid shape: a fill, or a satin across the shape.
        let solid = |i: usize| {
            matches!(shapes[i].geometry, Geometry::Fill { .. })
                && !matches!(kind(i), Kind::Run | Kind::Skip | Kind::Manual)
                && !(kind(i) == Kind::Satin && shapes[i].params.is_border())
        };
        // Sewn only round its edge.
        let edge_only = |i: usize| match &shapes[i].geometry {
            Geometry::Fill { .. } => kind(i) == Kind::Run || (kind(i) == Kind::Satin && shapes[i].params.is_border()),
            Geometry::Stroke { lines, .. } => !shapes[i].outline && lines.iter().any(|(_, closed)| *closed),
        };

        let mut outline_only = Vec::new();
        for &i in &live {
            let b = bounds[i];
            let small = b.width().min(b.height()) / 10.0;
            if small < 4.0 || !edge_only(i) || text(i) {
                continue;
            }
            // Something solid about its size over most of it: it's filled.
            let filled = live.iter().any(|&j| {
                j != i && solid(j) && area(&bounds[j]) <= 4.0 * area(&b) && {
                    let u = bounds[j];
                    let w = (u.max.x.min(b.max.x) - u.min.x.max(b.min.x)).max(0.0);
                    let h = (u.max.y.min(b.max.y) - u.min.y.max(b.min.y)).max(0.0);
                    w * h >= 0.5 * area(&b)
                }
            });
            if !filled {
                outline_only.push(json!({
                    "object": name(i), "kind": kind_name(kind(i)), "size_mm": mm(small),
                    "why": "sewn only round its edge with nothing filling it, so it reads as an empty outline rather than a shape: if it's meant to be solid, sew it as a fill (set_object kind fill, or a filled shape under it); a ring, frame or line drawing meant as an outline is fine",
                }));
            }
        }
        outline_only.truncate(20);

        // A patch border: a satin round the edge that holds everything else.
        let border = live
            .iter()
            .copied()
            .filter(|&i| kind(i) == Kind::Satin && edge_only(i))
            .filter(|&i| {
                let b = bounds[i];
                let others: Vec<usize> = live.iter().copied().filter(|&j| j != i).collect();
                let inside = others
                    .iter()
                    .filter(|&&j| {
                        let u = bounds[j];
                        u.min.x >= b.min.x - 10.0
                            && u.min.y >= b.min.y - 10.0
                            && u.max.x <= b.max.x + 10.0
                            && u.max.y <= b.max.y + 10.0
                    })
                    .count();
                others.len() >= 3 && inside * 10 >= others.len() * 9
            })
            .max_by(|&a, &b| area(&bounds[a]).total_cmp(&area(&bounds[b])))
            .and_then(|i| {
                let last = d.sew_order.iter().rev().copied().find(|&j| sewn(j));
                let width = crate::editor::objects::mean_satin_width(&shapes[i]);
                let mut why = Vec::new();
                if last != Some(i) {
                    why.push("it isn't sewn last: a border sewn early perforates the backing, and what's sewn after it pulls the patch out of shape inside it. Move it to the end of the sewing order (move_object to the last place)");
                }
                if width < 2.5 && !shapes[i].is_stitched_area() {
                    why.push("it's narrower than 2.5 mm: if this is a patch to be cut out, its edge needs 3 to 5 mm of satin to cover the cut and hold it (as a frame sewn on a garment it's fine)");
                }
                (!why.is_empty()).then(|| {
                    json!({ "object": name(i), "width_mm": mm(width), "sewn_last": last == Some(i), "why": why.join("; ") })
                })
            });

        // Lettering: its tallest letter, against what reads in thread.
        let least = if ed.doc.settings.hat_order { 6.5 } else { 5.0 };
        let mut small_lettering = Vec::new();
        for &i in live.iter().filter(|&&i| text(i)) {
            let Geometry::Fill { rings, rule } = &shapes[i].geometry else {
                continue;
            };
            let tallest = crate::stitch::satin::components(rings, *rule)
                .iter()
                .filter_map(|c| c.first())
                .map(|r| {
                    let (lo, hi) = r.iter().fold((f64::MAX, f64::MIN), |(lo, hi), p| (lo.min(p.y), hi.max(p.y)));
                    (hi - lo) / 10.0
                })
                .fold(0.0, f64::max);
            if tallest > 0.0 && tallest < least {
                small_lettering.push(json!({
                    "object": name(i), "tallest_letter_mm": mm(tallest), "least_mm": least,
                    "why": format!("letters under {least} mm tall{} close up in thread and won't read: make it bigger, or say fewer words larger", if least > 5.0 { " on a cap" } else { "" }),
                }));
            }
        }

        // Satin underlay set by hand that doesn't suit the column.
        let mut underlay_mismatch = Vec::new();
        for &i in live.iter().filter(|&&i| kind(i) == Kind::Satin) {
            let p = &shapes[i].params;
            let Some(m) = p.satin_underlay else { continue };
            if !p.underlay_on() || m == 0 || shapes[i].is_stitched_area() {
                continue;
            }
            let w = crate::editor::objects::mean_satin_width(&shapes[i]);
            let heavy = underlay::CONTOUR | underlay::ZIGZAG;
            let why = if w >= 5.0 && m & heavy == 0 {
                "a center walk alone can't hold a column this wide: it needs an edge walk and zigzag under it"
            } else if w < f.satin_underlay_from.max(1.5) && m & heavy != 0 {
                "an edge walk or zigzag under a column this narrow piles thread and pokes out of its sides"
            } else {
                continue;
            };
            underlay_mismatch.push(json!({
                "object": name(i), "width_mm": mm(w), "fix": { "satin_underlay": "auto" }, "why": why,
            }));
        }
        underlay_mismatch.truncate(20);

        // Grounds: fills that three or more others are sewn on.
        let holds = |g: usize, i: usize| {
            let (u, b) = (bounds[g], bounds[i]);
            u.min.x <= b.min.x && u.min.y <= b.min.y && u.max.x >= b.max.x && u.max.y >= b.max.y
        };
        let grounds: Vec<usize> = live
            .iter()
            .copied()
            .filter(|&g| {
                solid(g)
                    && kind(g) == Kind::Fill
                    && live.iter().filter(|&&i| i != g && solid(i) && place[g] < place[i] && holds(g, i)).count() >= 3
            })
            .collect();
        let inside = |j: usize, p: P| {
            let b = bounds[j];
            p.x >= b.min.x
                && p.x <= b.max.x
                && p.y >= b.min.y
                && p.y <= b.max.y
                && match &shapes[j].geometry {
                    Geometry::Fill { rings, rule } => crate::geom::point_inside(rings, *rule, p),
                    Geometry::Stroke { .. } => false,
                }
        };
        // The lines a running stitch follows.
        let run_lines = |i: usize| -> Vec<Vec<P>> {
            match &shapes[i].geometry {
                Geometry::Fill { rings, .. } => rings.iter().map(|r| {
                    let mut r = r.clone();
                    if let Some(&first) = r.first() {
                        r.push(first);
                    }
                    r
                }).collect(),
                Geometry::Stroke { lines, .. } => lines.iter().map(|(l, _)| l.clone()).collect(),
            }
        };
        let is_run = |i: usize| {
            !shapes[i].outline
                && !text(i)
                && match &shapes[i].geometry {
                    Geometry::Fill { .. } => kind(i) == Kind::Run,
                    Geometry::Stroke { .. } => matches!(kind(i), Kind::Run) || shapes[i].params.kind.is_none(),
                }
        };
        let flagged: Vec<String> = outline_only.iter().filter_map(|x| x["object"].as_str().map(str::to_string)).collect();

        // Lines sewn across a ground, over nothing else: what's not part of
        // the picture there is clutter on the background.
        let mut lines_on_ground = Vec::new();
        if !grounds.is_empty() {
            for &i in live.iter().filter(|&&i| is_run(i) && !flagged.contains(&name(i))) {
                let lines = run_lines(i);
                let length = lines
                    .iter()
                    .map(|l| crate::geom::polyline_length(l))
                    .sum::<f64>()
                    / 10.0;
                if length < 10.0 {
                    continue;
                }
                let pts: Vec<P> = lines
                    .iter()
                    .flat_map(|l| crate::geom::sample_by_arclength(l, 10.0).into_iter().map(|(p, _)| p))
                    .collect();
                if pts.len() < 4 {
                    continue;
                }
                let bare = pts
                    .iter()
                    .filter(|&&p| {
                        grounds.iter().any(|&g| g != i && inside(g, p))
                            && !live.iter().any(|&j| j != i && !grounds.contains(&j) && solid(j) && inside(j, p))
                    })
                    .count();
                if bare * 2 >= pts.len() {
                    lines_on_ground.push(json!({
                        "object": name(i), "length_mm": mm(length),
                        "why": "a line sewn across the ground over nothing else: unless it's part of the picture (a road, a horizon, a motion line you meant), it's clutter on the background, and its thread lies on top of the ground's rows",
                    }));
                }
            }
        }
        lines_on_ground.truncate(20);

        // Small filled shapes sewn only as their outline, inside a shape of
        // another color: what tracing leaves behind (a speck, a stray
        // highlight), sewn as a little loop of running stitch.
        let mut stray_loops = Vec::new();
        for &i in live.iter().filter(|&&i| matches!(shapes[i].geometry, Geometry::Fill { .. }) && is_run(i)) {
            let b = bounds[i];
            let big = b.width().max(b.height()) / 10.0;
            if big >= 8.0 {
                continue;
            }
            let c = P::new((b.min.x + b.max.x) / 2.0, (b.min.y + b.max.y) / 2.0);
            // On another color's shape, or in a hole the trace left in one
            // (its outline all round it).
            let other = |j: usize| j != i && solid(j) && !grounds.contains(&j) && shapes[j].color != shapes[i].color;
            let on = live
                .iter()
                .copied()
                .find(|&j| other(j) && inside(j, c))
                .or_else(|| live.iter().copied().find(|&j| other(j) && holds(j, i)));
            if let Some(j) = on {
                stray_loops.push(json!({
                    "object": name(i), "size_mm": mm(big), "inside": name(j),
                    "why": "a small filled shape sewn only as a loop of running stitch inside another color: usually a speck the trace left. Delete it, or if it's a detail that matters (an eye, a highlight), sew it as fill (set_object kind fill) when it's at least 1.5 mm",
                }));
            }
        }
        stray_loops.truncate(20);
        (outline_only, border, small_lettering, underlay_mismatch, lines_on_ground, stray_loops)
    }

    /// The gaps sewn across (the document's Connect) whose thread shows on
    /// what it lies over: another color, or cloth it stands out on, with
    /// nothing sewn later to cover it. (A gap across its own color, or one
    /// a later object covers, is out of sight, and isn't counted.)
    pub fn bridges_in_view(&self, ed: &Editor) -> usize {
        let shapes = &ed.doc.shapes;
        let mut place = vec![usize::MAX; shapes.len()];
        for (n, &i) in ed.design.sew_order.iter().enumerate() {
            if let Some(p) = place.get_mut(i) {
                *p = n;
            }
        }
        let bounds: Vec<crate::geom::Bounds> = shapes.iter().map(shape_bounds).collect();
        self.bridges_in_view_with(ed, &bounds, &place)
    }

    fn bridges_in_view_with(
        &self,
        ed: &Editor,
        bounds: &[crate::geom::Bounds],
        place: &[usize],
    ) -> usize {
        let d = &ed.design;
        let shapes = &ed.doc.shapes;
        let cloth = ed.doc.settings.cloth;
        let covers: Vec<usize> = (0..shapes.len())
            .filter(|&i| {
                d.per_shape.get(i).copied().unwrap_or(0) > 0
                    && matches!(shapes[i].geometry, Geometry::Fill { .. })
                    && !matches!(shapes[i].params.kind.unwrap_or(Kind::Fill), Kind::Run | Kind::Skip | Kind::Manual)
                    && !shapes[i].params.is_border()
            })
            .collect();
        let inside = |j: usize, q: P| {
            let b = bounds[j];
            q.x >= b.min.x
                && q.x <= b.max.x
                && q.y >= b.min.y
                && q.y <= b.max.y
                && match &shapes[j].geometry {
                    Geometry::Fill { rings, rule } => crate::geom::point_inside(rings, *rule, q),
                    Geometry::Stroke { .. } => false,
                }
        };
        let mut shown = 0;
        for &(a, b) in &d.bridges {
            // The stitch it is: its thread, and the object it's sewn for.
            let mut found = None;
            'find: for (bi, blk) in d.blocks.iter().enumerate() {
                for (ri, run) in blk.runs.iter().enumerate() {
                    if let Some(k) = run.pts.windows(2).position(|w| w[0] == a && w[1] == b) {
                        let shape = d
                            .stitch_shapes
                            .get(bi)
                            .and_then(|x| x.get(ri))
                            .and_then(|x| x.iter().filter(|(pos, _)| *pos <= k + 1).next_back())
                            .map(|&(_, s)| s);
                        found = Some((blk.color, shape));
                        break 'find;
                    }
                }
            }
            let Some((thread, shape)) = found else {
                shown += 1;
                continue;
            };
            let at = shape.map_or(usize::MAX, |s| place[s]);
            let n = (a.dist(b) / 5.0).ceil().max(1.0) as usize;
            let showing = (0..n)
                .filter(|&k| {
                    let q = a.lerp(b, (k as f64 + 0.5) / n as f64);
                    if covers.iter().any(|&j| place[j] > at && place[j] != usize::MAX && inside(j, q)) {
                        return false;
                    }
                    let under = covers
                        .iter()
                        .copied()
                        .filter(|&j| place[j] <= at && inside(j, q))
                        .max_by_key(|&j| place[j])
                        .map_or(cloth, |j| shapes[j].color);
                    crate::design::contrast(thread, under) > 0.5
                })
                .count();
            // (A millimetre of it in sight is a line you see.)
            if showing as f64 * a.dist(b) / n as f64 >= 10.0 {
                shown += 1;
            }
        }
        shown
    }

    /// Settings that would cut trims, each tried on a copy of the design
    /// (planned side by side): those that save any, with what they come to.
    pub fn trim_what_ifs(&self, ed: &Editor, trims: usize) -> Vec<Value> {
        // (Planning the design over again for each try is the cost of a
        // review: once for a design as it stands, however often it's asked.)
        let key = (self.window().tab, ed.replans, ed.doc.rev(), trims);
        if let Some((k, v)) = &*ed.what_ifs.borrow()
            && *k == key
        {
            return v.clone();
        }
        let v = self.trim_what_ifs_now(ed, trims);
        *ed.what_ifs.borrow_mut() = Some((key, v.clone()));
        v
    }

    pub fn trim_what_ifs_now(&self, ed: &Editor, trims: usize) -> Vec<Value> {
        let s = &ed.doc.settings;
        let mut tries: Vec<(&str, Option<bool>, Option<f64>, Option<f64>)> = Vec::new();
        // (Across what the thread blends into first: it's the one that
        // doesn't show.)
        for (label, b) in [("Blend 6 mm", 6.0), ("Blend 12 mm", 12.0)] {
            if s.blend_mm < b {
                tries.push((label, None, None, Some(b)));
            }
        }
        if !s.over_sewn {
            tries.push(("Sew over fill", Some(true), None, None));
        }
        for c in [2.0, 3.0] {
            if s.connect_mm < c {
                tries.push((
                    if c == 2.0 {
                        "Connect 2 mm"
                    } else {
                        "Connect 3 mm"
                    },
                    None,
                    Some(c),
                    None,
                ));
            }
        }
        if !s.over_sewn && s.connect_mm < 3.0 {
            tries.push((
                "Sew over fill and Connect 3 mm",
                Some(true),
                Some(3.0),
                None,
            ));
        }
        if tries.is_empty() || trims == 0 {
            return Vec::new();
        }
        // The thread in plain sight now: travel lying on finished
        // stitching, and gaps sewn across bare fabric. A setting "shows"
        // when it adds to that.
        let in_view = |d: &crate::design::Design| {
            crate::checks::exposed_travel(d)
                .iter()
                .map(|e| e.mm)
                .sum::<f64>()
                + d.bridges
                    .iter()
                    .map(|(a, b)| a.dist(*b) / 10.0)
                    .sum::<f64>()
                + d.blends
                    .iter()
                    .flat_map(|w| w.windows(2))
                    .map(|w| w[0].dist(w[1]) / 10.0)
                    .sum::<f64>()
        };
        let now = in_view(&ed.design);
        let in_view = &in_view;
        // And drawn, framed on the design: of that thread, what lies on a
        // color not its own (a line that shows) rather than on its own
        // (texture), from where the drawing changes color.
        let frame = {
            let b = ed.design.bounds();
            crate::geom::Bounds {
                min: b.min - P::new(20.0, 20.0),
                max: b.max + P::new(20.0, 20.0),
            }
        };
        let opt = crate::formats::preview::PreviewOptions {
            hoop_mm: None,
            hoop_shape: ed.doc.settings.hoop().shape,
            background: ed.doc.settings.cloth,
            show_jumps: false,
            thread_mm: THREAD_MM,
            marks: Vec::new(),
            region: Some(frame),
            art: None,
        };
        // (As the picture is really drawn: a tall one is held to 4096 px high.)
        let px_per_mm = (LOOK_PX as f64 / (frame.width() / 10.0).max(1.0))
            .min(4096.0 / (frame.height() / 10.0).max(1.0));
        let drawn = crate::formats::preview::render_rgba(&ed.design, &opt, LOOK_PX).ok();
        let (drawn, opt) = (&drawn, &opt);
        let doc = &ed.doc;
        // The browser has no native threads. Use the planner's bounded
        // worker count and its sequential path on single-threaded targets.
        let planned = crate::design::in_parallel(tries.clone(), |(_, over, connect, blend)| {
            let mut d = doc.clone();
            if let Some(b) = blend {
                d.settings.blend_mm = b;
            }
            if let Some(o) = over {
                d.settings.over_sewn = o;
            }
            if let Some(c) = connect {
                d.settings.connect_mm = c;
            }
            let p = crate::design::caught(|| d.plan()).ok()?;
            let contrast = drawn.as_ref().and_then(|now| {
                let then =
                    crate::formats::preview::render_rgba(&p, opt, LOOK_PX).ok()?;
                Some(
                    changed_px(now, &then) as f64 / (THREAD_MM * px_per_mm * px_per_mm),
                )
            });
            Some((
                p.trim_count(),
                p.bridges.len(),
                (in_view(&p) - now).max(0.0),
                contrast,
            ))
        });
        tries
            .iter()
            .zip(planned)
            .filter_map(|(&(change, over, connect, blend), got)| {
                let (n, gaps, shown, contrast) = got?;
                // (Not known to lie on its own color is taken to show.)
                let line = contrast.unwrap_or(shown).min(shown);
                (n < trims).then(|| {
                    let mut set = serde_json::Map::new();
                    if let Some(o) = over {
                        set.insert("over_sewn".into(), json!(o));
                    }
                    if let Some(c) = connect {
                        set.insert("connect_mm".into(), json!(c));
                    }
                    if let Some(b) = blend {
                        set.insert("blend_mm".into(), json!(b));
                    }
                    json!({
                        "change": change, "set_document": set, "trims": n, "saves": trims - n,
                        "gaps_sewn_in_view": gaps,
                        "thread_in_view_mm": mm(shown),
                        "on_another_color_mm": mm(line),
                        "shows": line > SHOWS_MM,
                    })
                })
            })
            .collect()
    }

    pub fn tool_render(&mut self, ed: &mut Editor, args: &Value) -> Result<ToolResult, String> {
        let width = args
            .get("width_px")
            .and_then(Value::as_u64)
            .unwrap_or(900)
            .clamp(200, 2000) as u32;
        let show_jumps = args
            .get("show_jumps")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let fit_hoop = match args.get("fit") {
            None => false,
            Some(v) => match v.as_str() {
                Some("design") => false,
                Some("hoop") => true,
                _ => return Err("fit must be design or hoop".into()),
            },
        };
        let artwork = match args.get("artwork") {
            None => false,
            Some(v) => v.as_bool().ok_or("`artwork` must be true or false")?,
        };
        let thread_mm = match args.get("thread_mm") {
            None => self.window().preview_thread_mm.unwrap_or(PREVIEW_THREAD_DEFAULT_MM),
            Some(v) => v.as_f64()
                .filter(|w| (PREVIEW_THREAD_MIN_MM..=PREVIEW_THREAD_MAX_MM).contains(w))
                .ok_or_else(|| format!("thread_mm must be a number from {PREVIEW_THREAD_MIN_MM} to {PREVIEW_THREAD_MAX_MM}"))?,
        };
        let region = self.preview_region(ed, args)?;
        let art = artwork.then(|| self.artwork(ed));
        let opt = PreviewOptions {
            hoop_mm: fit_hoop.then(|| ed.doc.settings.hoop),
            hoop_shape: ed.doc.settings.hoop().shape,
            background: ed.doc.settings.cloth,
            show_jumps,
            thread_mm,
            marks: self.note_marks.clone(),
            region,
            art,
        };
        let png = render_png(&ed.design, &opt, width).map_err(|e| format!("{e:#}"))?;
        let b = ed.design.bounds();
        let legend: Vec<String> = ed.design
            .sew_order
            .iter()
            .filter(|&&i| ed.design.per_shape.get(i).copied().unwrap_or(0) > 0)
            .map(|&i| {
                format!(
                    "{} ({}, {})",
                    ed.names[i],
                    kind_name(ed.doc.shapes[i].params.kind.unwrap_or(Kind::Fill)),
                    hex(ed.doc.shapes[i].color)
                )
            })
            .collect();
        let mut text = format!(
            "{:.1} × {:.1} mm, {} stitches, {} colors. Sewing order: {}.",
            b.width() / 10.0,
            b.height() / 10.0,
            ed.design.stitch_count(),
            ed.design.blocks.len(),
            legend.join(" → ")
        );
        if artwork {
            text.push_str(" Showing the artwork as drawn, not the stitches.");
        }
        if let Some(r) = region {
            text.push_str(&format!(
                " Close-up: {:.1} × {:.1} mm around ({:.1}, {:.1}).",
                r.width() / 10.0,
                r.height() / 10.0,
                r.center().x / 10.0,
                r.center().y / 10.0
            ));
        }
        Ok(ToolResult {
            content: vec![Content::Image(png), Content::Text(text)],
            is_error: false,
        })
    }

    pub fn fit_view(&mut self) {
        self.fit_request = true;
    }

    /// render_preview's close-up, from `region` or `object` (design units).
    pub fn preview_region(&mut self, ed: &mut Editor, args: &Value) -> Result<Option<Bounds>, String> {
        let region = args.get("region").filter(|v| !v.is_null());
        let object = args.get("object").filter(|v| !v.is_null());
        match (region, object) {
            (Some(_), Some(_)) => Err("pass region or object, not both".into()),
            (Some(r), None) => {
                let num = |k: &str| {
                    r.get(k)
                        .and_then(Value::as_f64)
                        .filter(|v| v.is_finite())
                        .ok_or(format!("region.{k} must be a number"))
                };
                let (x, y) = (num("x_mm")?, num("y_mm")?);
                let (w, h) = (num("width_mm")?, num("height_mm")?);
                if w < 1.0 || h < 1.0 {
                    return Err("a region must be at least 1 mm wide and high".into());
                }
                Ok(Some(Bounds {
                    min: P::new((x - w / 2.0) * 10.0, (y - h / 2.0) * 10.0),
                    max: P::new((x + w / 2.0) * 10.0, (y + h / 2.0) * 10.0),
                }))
            }
            (None, Some(o)) => {
                let i = self.resolve(ed, Some(o))?;
                let b = shape_bounds(&ed.doc.shapes[i]);
                if b.is_empty() {
                    return Err(format!("{} has nothing to show", ed.names[i]));
                }
                // Room around it: a tenth of its size, at least 2 mm, and
                // never less than 5 mm across in all.
                let c = b.center();
                let half = |s: f64| (s * 0.6).max(s / 2.0 + 20.0).max(25.0);
                let (hw, hh) = (half(b.width()), half(b.height()));
                Ok(Some(Bounds {
                    min: P::new(c.x - hw, c.y - hh),
                    max: P::new(c.x + hw, c.y + hh),
                }))
            }
            (None, None) => Ok(None),
        }
    }

    /// The document's shapes as drawn, for render_preview's artwork view:
    /// what's hidden or not sewn left out.
    pub fn artwork(&self, ed: &Editor) -> Vec<Art> {
        ed.doc
            .shapes
            .iter()
            .filter(|s| !s.params.hidden() && s.params.kind != Some(Kind::Skip))
            .map(|s| match &s.geometry {
                Geometry::Fill { rings, rule } => Art::Fill {
                    rings: rings.clone(),
                    rule: *rule,
                    color: s.color,
                },
                Geometry::Stroke { lines, width } => Art::Stroke {
                    lines: lines.clone(),
                    width: *width,
                    color: s.color,
                },
            })
            .collect()
    }
}

/// Where an agent's tools run: the editor and the workspace, and the
/// window, which has tools of its own (tabs, files, the machine, teaching,
/// the person's notes and choices). The document tools are the core's
/// ([`Workspace::document_tool`]); [`run_tool`] tries them first, then the
/// window's.
pub trait Agent {
    /// The workspace and the editor the tools work on.
    fn parts(&mut self) -> (&mut Workspace, &mut Editor);
    /// One of the window's own tools; None: it has none of that name.
    fn window_tool(&mut self, name: &str, args: &Value) -> Option<Result<ToolResult, String>>;
    /// Why whoever is calling may not use the tool `name`, if they may
    /// not. Asked before every tool runs, a batch's steps included, so a
    /// tool kept from a caller can't be reached inside a batch.
    fn refuses(&self, _name: &str) -> Option<String> {
        None
    }
    /// Every tool served, as MCP lists them (each with its `inputSchema`):
    /// arguments a tool doesn't take are refused. None listed: none are.
    fn tool_specs(&self) -> &Value {
        static NONE: Value = Value::Null;
        &NONE
    }
    /// Which document is in front and how many are open: a tool that
    /// changed them can't be rolled back into the one it began in.
    fn documents(&self) -> (usize, usize) {
        (0, 1)
    }
}

/// The document tools on their own, with no window: what a tool runs
/// when it runs others (a batch of its own steps, say).
pub struct Core<'a> {
    pub ws: &'a mut Workspace,
    pub ed: &'a mut Editor,
}

impl Agent for Core<'_> {
    fn parts(&mut self) -> (&mut Workspace, &mut Editor) {
        (self.ws, self.ed)
    }

    fn window_tool(&mut self, _name: &str, _args: &Value) -> Option<Result<ToolResult, String>> {
        None
    }
}

/// Run one tool against the live document.
pub fn run_tool(a: &mut (impl Agent + ?Sized), name: &str, args: &Value) -> ToolResult {
    if let Some(no) = a.refuses(name) {
        return ToolResult::error(no);
    }
    let args = &match check_args(a.tool_specs(), name, args) {
        Ok(args) => args,
        Err(e) => return ToolResult::error(e),
    };
    // Inside a batch, only a step that reads the stitches waits for them.
    let reads = reads_stitches(name);
    {
        let (ws, ed) = a.parts();
        if reads {
            ws.plan_now(ed);
        }
        if (reads || !ed.batching) && ws.dirty_needs_plan(ed) {
            ws.replan(ed);
        }
        // (get_design still answers, and says so: it's how the object
        // that can't be planned is found.)
        if reads && name != "get_design" && !ed.plan_is_current() {
            return ToolResult::error("The current stitches are unavailable. Undo the last edit or change the design and try again.");
        }
    }
    // A short answer was asked for: what's wrong now, to tell what's new.
    let terse = args.get("terse").and_then(Value::as_bool) == Some(true);
    let before = (terse && !matches!(name, "batch" | "make_picture" | "reference_shapes")).then(|| {
        let (ws, ed) = a.parts();
        ws.problems(ed)
    });
    if name == "set_object" && args.get("objects").is_some_and(|v| !v.is_null()) {
        let (ws, ed) = a.parts();
        return ws.set_objects(ed, args);
    }
    let result = if name == "batch" {
        return tool_batch(a, args);
    } else {
        let own = {
            let (ws, ed) = a.parts();
            ws.document_tool(ed, name, args)
        };
        match own {
            Some(r) => r,
            None => a
                .window_tool(name, args)
                .unwrap_or_else(|| Err(format!("unknown tool '{name}'"))),
        }
    };
    let (ws, ed) = a.parts();
    if !ed.batching && !ed.defer_plan && ws.dirty_needs_plan(ed) {
        ws.replan(ed);
    } else if ed.batching || ed.defer_plan {
        // Later steps name objects as they are now (names are cheap).
        ed.names = ed.doc.object_names();
    }
    let result = result.unwrap_or_else(ToolResult::error);
    match before {
        Some(before) if !result.is_error => ws.terse_result(ed, result, &before),
        _ => result,
    }
}

/// An open design as it was before a call: its document, how long its
/// history was, and what was selected. A call that fails goes back to it.
struct Before {
    doc: Document,
    undo: usize,
    redo_cleared: u64,
    selected: Option<usize>,
    multi: Vec<usize>,
    images: Vec<String>,
    isolated: Vec<String>,
    deleted_names: Vec<String>,
    agent_set: std::collections::HashMap<u32, std::collections::HashSet<&'static str>>,
    modified: bool,
    pins: (Vec<usize>, Option<(Vec<usize>, Vec<usize>)>),
}

impl Before {
    fn of(ws: &Workspace, ed: &Editor) -> Self {
        Before {
            doc: ed.doc.clone(),
            undo: ed.undo.len(),
            redo_cleared: ed.redo_cleared,
            selected: ed.selected,
            multi: ed.multi.clone(),
            images: ed.images.clone(),
            isolated: ed.isolated.clone(),
            deleted_names: ed.deleted_names.clone(),
            agent_set: ed.agent_set.clone(),
            modified: ed.modified,
            pins: (ws.agent_pins.clone(), ws.agent_pin_listed.clone()),
        }
    }

    /// Whether the design has been changed since: an undo step made (or
    /// made and dropped again), or something edited where it is.
    fn changed(&self, ed: &Editor) -> bool {
        ed.redo_cleared != self.redo_cleared
            || ed.undo.len() != self.undo
            || ed.doc.rev() != self.doc.rev()
            || crate::editor::history::plan_changed(&ed.doc, &self.doc)
            || !crate::editor::history::docs_snap_eq(&ed.doc, &self.doc)
    }

    /// Put it all back, with `redo` (which was taken out for the call).
    fn put_back(self, ws: &mut Workspace, ed: &mut Editor, redo: Vec<Document>) {
        ed.doc = self.doc;
        ed.undo.truncate(self.undo);
        ed.redo = redo;
        ed.redo_cleared = self.redo_cleared;
        ed.stable = ed.doc.clone();
        ed.selected = self.selected;
        ed.multi = self.multi;
        ed.images = self.images;
        ed.isolated = self.isolated;
        ed.deleted_names = self.deleted_names;
        ed.agent_set = self.agent_set;
        ed.modified = self.modified;
        (ws.agent_pins, ws.agent_pin_listed) = self.pins;
        ed.dirty = true;
        ws.replan_soon(ed);
    }
}

/// [`run_tool`], all or nothing: a call that answers with an error leaves
/// the design as it was, whatever it had done by then, and one that works
/// is one undo step, however many edits it took. (A batch that isn't atomic
/// is its steps, each run by this.) A panic inside a tool is answered as an
/// error too, rather than taking the app (or the headless server) down with
/// it, the same guard the stitch planner has; `batching` goes back to what
/// it was so a panicking batch can't leave it set.
pub fn run_tool_caught(a: &mut (impl Agent + ?Sized), name: &str, args: &Value) -> ToolResult {
    let (was_batching, was_defer_plan) = {
        let ed = a.parts().1;
        (ed.batching, ed.defer_plan)
    };
    let panicked = |e: &Box<dyn std::any::Any + Send>| {
        ToolResult::error(format!("`{name}` panicked: {}", crate::editor::planner::panic_text(e)))
    };
    if is_read_only_tool(name) {
        return crate::design::caught(|| run_tool(a, name, args)).unwrap_or_else(|e| {
            let ed = a.parts().1;
            ed.batching = was_batching;
            ed.defer_plan = was_defer_plan;
            panicked(&e)
        });
    }
    let atomic_batch =
        name == "batch" && args.get("atomic").and_then(Value::as_bool) != Some(false);
    // Undo, redo, opening a file and the like say for themselves what
    // becomes of the history.
    let one_step = !must_keep_redo_live(name) || atomic_batch;
    let (before, redo0, was_held) = {
        let (ws, ed) = a.parts();
        let before = Before::of(ws, ed);
        // (Taken, not copied: it's whole documents.)
        let redo0 = if one_step {
            std::mem::take(&mut ed.redo)
        } else {
            ed.redo.clone()
        };
        (before, redo0, std::mem::replace(&mut ed.hold_history, one_step))
    };
    // A tool that switched tabs swapped the live document out from
    // under the snapshot: putting it back would give two tabs the
    // same file, so only `batching` is restored then.
    let tabs0 = a.documents();
    let result = crate::design::caught(|| run_tool(a, name, args));
    let same = a.documents() == tabs0;
    let (ws, ed) = a.parts();
    ed.hold_history = was_held;
    if result.is_err() {
        ed.batching = was_batching;
        ed.defer_plan = was_defer_plan;
    }
    let failed = result.as_ref().map_or(true, |r| r.is_error);
    if !same || (!one_step && result.is_ok()) {
        // (Nothing here to put back.)
    } else if failed && (result.is_err() || before.changed(ed)) {
        before.put_back(ws, ed, redo0);
    } else {
        // (Nothing cleared what could be redone, as when `save` only
        // writes the settings in, or a tool finds nothing to do.)
        if ed.redo_cleared == before.redo_cleared {
            ed.redo = redo0;
        }
        if failed {
            (ed.selected, ed.multi, ed.images) = (before.selected, before.multi, before.images);
        }
        ed.undo.truncate(before.undo + 1);
    }
    ed.trim_history();
    result.unwrap_or_else(|e| panicked(&e))
}

/// `batch`: several tools in one call, all or nothing and one undo step.
pub fn tool_batch(a: &mut (impl Agent + ?Sized), args: &Value) -> ToolResult {
    let terse = args.get("terse").and_then(Value::as_bool) == Some(true);
    let (was, before) = {
        let (ws, ed) = a.parts();
        let before = terse.then(|| ws.problems(ed));
        let was = std::mem::replace(&mut ed.batching, true);
        if !was {
            // (None left over from a batch that failed.)
            ws.agent_pins.clear();
            ws.agent_pin_listed = None;
        }
        (was, before)
    };
    let mut r = tool_batch_steps(a, args);
    let (ws, ed) = a.parts();
    ed.batching = was;
    ed.trim_history();
    if !was && !ed.defer_plan && (ed.dirty || ws.dirty_needs_plan(ed)) {
        ws.replan(ed);
    }
    // The short answer: what ran, what it added, what the steps that
    // only read found, and what's wrong now that wasn't.
    if let Some(before) = before.filter(|_| !r.is_error) {
        let full: Value = serde_json::from_str(&text_of(&r)).unwrap_or(Value::Null);
        let steps = full["results"].as_array().cloned().unwrap_or_default();
        let mut out = json!({ "ok": true, "steps": steps.len() });
        let added: Vec<Value> = steps
            .iter()
            .flat_map(|s| added_names(&s["result"]))
            .collect();
        if !added.is_empty() {
            out["added"] = Value::Array(added);
        }
        let read: Vec<Value> = steps
            .iter()
            .filter(|s| s["tool"].as_str().is_some_and(only_reads))
            .cloned()
            .collect();
        if !read.is_empty() {
            out["results"] = Value::Array(read);
        }
        ws.report_new_problems(ed, &mut out, &before);
        let images: Vec<Content> = std::mem::take(&mut r.content)
            .into_iter()
            .filter(|c| matches!(c, Content::Image(_)))
            .collect();
        r = ToolResult::json(&out);
        r.content.extend(images);
    }
    r
}

/// The steps of a batch (see [`tool_batch`]).
pub fn tool_batch_steps(a: &mut (impl Agent + ?Sized), args: &Value) -> ToolResult {
    let Some(steps) = args.get("steps").and_then(Value::as_array) else {
        return ToolResult::error("`steps` must be a list of {tool, arguments}");
    };
    // (A bound on what one call can do, not on a tool's own steps:
    // `set_object` with `objects` is one step for each of them.)
    let own = args.get("_each_object").and_then(Value::as_bool) == Some(true);
    if steps.len() > BATCH_STEPS && !own {
        return ToolResult::error(format!(
            "at most {BATCH_STEPS} steps in a batch: send the rest in another (set_object takes `objects` to change many alike in one step)"
        ));
    }
    let atomic = args.get("atomic").and_then(Value::as_bool).unwrap_or(true);
    let before = {
        let (ws, ed) = a.parts();
        Before::of(ws, ed)
    };
    let (undo0, cleared0) = (before.undo, before.redo_cleared);
    // For atomic batches, hold the redo steps so a rollback or read-only
    // batch restores them; non-atomic batches have no rollback, so `undo`,
    // `redo` and tab-switching steps operate on each document's live redo.
    let mut redo0 = atomic.then(|| std::mem::take(&mut a.parts().1.redo));
    // Steps that did something a rollback can't take back.
    let mut outside: Vec<&str> = Vec::new();
    let mut results: Vec<Value> = Vec::new();
    let mut report = Vec::new();
    let mut images = Vec::new();
    // The objects' names before each step, to say which step took away
    // one a later step names.
    let mut names_before: Vec<Vec<String>> = Vec::new();
    for (k, step) in steps.iter().enumerate() {
        names_before.push(a.parts().1.names.clone());
        let tool = step.get("tool").and_then(Value::as_str).unwrap_or("");
        // (A step with `args` or `params` for `arguments` would run with
        // none, and fail for want of one of them: say what a step is.)
        let odd = step
            .as_object()
            .and_then(|o| {
                o.keys()
                    .find(|k| !matches!(k.as_str(), "tool" | "arguments"))
            })
            .map(|k| {
                format!(
                    "a step doesn't take `{k}`: it is {{\"tool\": name, \"arguments\": {{…}}}}."
                )
            })
            .or((tool.is_empty()).then(|| {
                "a step needs a `tool`: it is {\"tool\": name, \"arguments\": {…}}.".to_string()
            }));
        let failed = |msg: String| {
            if atomic {
                format!(
                    "Step {k} ({tool}) failed: {msg} Nothing was changed: the batch is all or nothing."
                )
            } else {
                format!("Step {k} ({tool}) failed: {msg} Steps before it were kept.")
            }
        };
        // Opening a file clears the history, so it couldn't be rolled
        // back; nor could a step in another document (the batch's undo
        // step and its rollback belong to the one it began in).
        let outcome = if let Some(odd) = odd {
            Err(odd)
        } else if tool == "batch"
            || (atomic
                && matches!(
                    tool,
                    "undo" | "redo" | "open_file" | "switch_document" | "new_document" | "make_editable"
                ))
        {
            Err(format!("`{tool}` can't run inside an atomic batch."))
        } else {
            resolve_refs(step.get("arguments").unwrap_or(&json!({})), &results).map(|args| {
                // Atomic batches already hold a full rollback snapshot (`before`),
                // so per-step document cloning would be redundant O(N) work.
                if atomic {
                    let was_defer = a.parts().1.defer_plan;
                    crate::design::caught(|| run_tool(a, tool, &args)).unwrap_or_else(|e| {
                        let ed = a.parts().1;
                        ed.batching = true;
                        ed.defer_plan = was_defer;
                        ToolResult::error(format!(
                            "`{tool}` panicked: {}",
                            crate::editor::planner::panic_text(&e)
                        ))
                    })
                } else {
                    run_tool_caught(a, tool, &args)
                }
            })
        };
        let r = outcome.unwrap_or_else(ToolResult::error);
        if r.is_error {
            let why = text_of(&r);
            let mut msg = failed(why.clone());
            if let Some(note) = gone_in_batch(&why, &names_before, steps) {
                msg.push(' ');
                msg.push_str(&note);
            }
            if atomic {
                msg.push_str(&format!(
                    " Fix step {k} (or leave it out) and send the batch again."
                ));
            }
            if atomic {
                let (ws, ed) = a.parts();
                before.put_back(ws, ed, redo0.take().unwrap_or_default());
                // (A save that went through wrote the design the
                // rollback has just taken back: the file isn't this.)
                ed.modified |= outside.contains(&"save");
                if !outside.is_empty() {
                    msg.push_str(&format!(
                        " (The design is as it was, but these steps had already run and aren't undone: {}.)",
                        outside.join(", ")
                    ));
                }
            } else {
                let (ws, ed) = a.parts();
                ws.apply_agent_pins(ed);
            }
            let mut r = ToolResult::json(&json!({
                "error": msg,
                "failed_step": { "step": k, "tool": tool, "arguments": step.get("arguments").cloned().unwrap_or(json!({})) },
                "results": report,
            }));
            r.is_error = true;
            return r;
        }
        let text = text_of(&r);
        let value = serde_json::from_str(&text).unwrap_or(Value::String(text));
        images.extend(
            r.content
                .into_iter()
                .filter(|c| matches!(c, Content::Image(_))),
        );
        report.push(json!({ "step": k, "tool": tool, "result": value.clone() }));
        results.push(value);
        if matches!(
            tool,
            "save"
                | "export"
                | "export_names"
                | "export_sizes"
                | "send_to_skitch"
                | "send_to_machine"
                | "resolve_note"
                | "save_variant"
                | "start_variants"
                | "offer_choices"
                | "ask_teach_or_do"
                | "teach"
                | "make_picture"
        ) && let Some(name) = steps[k].get("tool").and_then(Value::as_str)
        {
            outside.push(name);
        }
    }
    // (Blocks an agent set a cut, a stop or a join in: kept as listed.)
    { let (ws, ed) = a.parts(); ws.apply_agent_pins(ed); }
    // Nothing changed (steps that only read): redo is as it was.
    if a.parts().1.undo.len() == undo0
        && let Some(redo) = redo0.take()
    {
        let ed = a.parts().1;
        ed.redo = redo;
        ed.redo_cleared = cleared0;
    }
    // One undo step for the lot.
    if atomic && a.parts().1.undo.len() > undo0 + 1 {
        a.parts().1.undo.truncate(undo0 + 1);
    }
    if let Some(label) = args.get("label").and_then(Value::as_str) {
        a.parts().0.status = label.to_string();
    }
    let mut out = ToolResult::json(&json!({ "results": report }));
    out.content.extend(images);
    out
}

impl Workspace {
    /// The document tools: one by `name`, or None (not one of them: the
    /// window's, or none at all). [`run_tool`] is how they're called.
    pub fn document_tool(&mut self, ed: &mut Editor, name: &str, args: &Value) -> Option<Result<ToolResult, String>> {
        Some(match name {
            "trace_image" => self.tool_trace_image(ed, args),
            "place_file" => self.tool_place_file(ed, args),
            "round_corners" => self.tool_round_corners(ed, args),
            "break_into_columns" => self.tool_break_into_columns(ed, args),
            "break_apart_applique" => self.tool_break_apart_applique(ed, args),
            "add_applique_around" => self.tool_add_applique_around(ed, args),
            "create_outlines" => self.tool_create_outlines(ed, args),
            "convert_trace" => self.tool_convert_trace(ed, args),
            "measure_stitching" => self.tool_measure_stitching(ed, args),
            "get_path" => self.tool_get_path(ed, args),
            "edit_path" => self.tool_edit_path(ed, args),
            "narrow_to_satin" => self.tool_narrow_to_satin(ed, args),
            "distort" => self.tool_distort(ed, args),
            "get_stitches" => self.tool_get_stitches(ed, args),
            "edit_stitches" => self.tool_edit_stitches(ed, args),
            "add_outline" => self.tool_add_outline(ed, args),
            "simplify" => self.tool_simplify(ed, args),
            "clean_up" => self.tool_clean_up(ed, args),
            "fix_issues" => self.tool_fix_issues(ed),
            "simplify_design" => self.tool_simplify_design(ed, args),
            "get_design" => Ok(ToolResult::json(&self.design_json(ed))),
            "get_cuts" => Ok(ToolResult::json(&self.cuts_json(ed))),
            "add_svg" => self.tool_add_svg(ed, args),
            "set_object" => self.tool_set_object(ed, args),
            "delete_object" => self.tool_delete_object(ed, args),
            "group_objects" => self.tool_group(ed, args),
            "ungroup_objects" => self.resolve_many(ed, args.get("objects")).and_then(|idx| {
                let mut out = 0;
                self.structural(ed, |d| {
                    out = d.ungroup(&idx)?;
                    if out == 0 {
                        anyhow::bail!("none of those is in a group");
                    }
                    Ok(())
                })
                .map_err(|e| e.to_string())?;
                self.replan_soon(ed);
                Ok(ToolResult::text(format!(
                    "{out} {} out of {} group.",
                    if out == 1 { "object is" } else { "objects are" },
                    if out == 1 { "its" } else { "their" }
                )))
            }),
            "move_object" => self.resolve(ed, args.get("object")).and_then(|i| {
                let to =
                    args.get("to")
                        .and_then(Value::as_u64)
                        .ok_or("`to` must be a non-negative integer")? as usize;
                let to = to.min(ed.doc.shapes.len() - 1);
                self.structural(ed, |d| {
                    let s = d.shapes.remove(i);
                    d.shapes.insert(to, s);
                    Ok(())
                })
                .map_err(|e| e.to_string())?;
                self.replan_soon(ed);
                Ok(ToolResult::text(format!(
                    "Sewing order: {}",
                    ed.names.join(" → ")
                )))
            }),
            "set_document" => self.tool_set_document(ed, args),
            "transform_objects" => self.tool_transform(ed, args),
            "list_machines" => Ok(ToolResult::json(&self.machines_json(ed))),
            "group_colors" => {
                self.group_colors(ed);
                Ok(ToolResult::text(format!(
                    "{} Sewing order: {}",
                    self.status,
                    ed.names.join(" → ")
                )))
            }
            "list_fonts" => {
                let q = args
                    .get("search")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_lowercase();
                let fonts: Vec<String> = crate::document::font_families()
                    .into_iter()
                    // (Names that begin with a dot are the system's own
                    // faces for its interface, not ones to set type in.)
                    .filter(|f| !f.starts_with('.') && f.to_lowercase().contains(&q))
                    .collect();
                // (BX fonts, named apart: their letters are digitized
                // already, sewn as they are at about their own size.)
                let bx: Vec<String> = crate::formats::bx::names()
                    .into_iter()
                    .filter(|f| f.to_lowercase().contains(&q))
                    .collect();
                Ok(ToolResult::json(
                    &json!({ "default": crate::document::default_font(), "fonts": fonts, "bx_fonts": bx }),
                ))
            }
            "duplicate_objects" => self.tool_duplicate(ed, args),
            "render_preview" => self.tool_render(ed, args),
            "review_design" => self.tool_review_design(ed),
            "check_design" => {
                let v: Vec<Value> = ed.issues
                    .iter()
                    .map(|x| issue_json(x, &ed.names))
                    .collect();
                // (What the person ignored is theirs: not listed, and not
                // to be fixed.)
                let ignored = ed.ignored.len();
                Ok(match (v.is_empty(), ignored) {
                    (true, 0) => ToolResult::text("No problems found."),
                    (true, n) => ToolResult::text(format!("No problems found. The person has ignored {n} issue(s) in this design: leave those alone.")),
                    (false, 0) => ToolResult::json(&json!(v)),
                    (false, n) => ToolResult::json(&json!({ "problems": v, "ignored_by_person": n, "note": "Issues the person ignored aren't listed: leave those alone." })),
                })
            }
            "get_svg" => ed.doc
                .to_svg_without_references()
                .map(ToolResult::text)
                .map_err(|e| format!("{e:#}")),
            "select" => match args.get("object") {
                None | Some(Value::Null) => {
                    ed.set_selection(&[]);
                    Ok(ToolResult::text("Selection cleared."))
                }
                v => self.resolve(ed, v).map(|i| {
                    ed.set_selection(&[i]);
                    ToolResult::text(format!("Selected {}.", ed.names[i]))
                }),
            },
            "redo" => {
                if self.apply_history(ed, crate::editor::History::Redo) {
                    self.replan_soon(ed);
                    Ok(ToolResult::text("Redone."))
                } else {
                    Ok(ToolResult::text("Nothing to redo."))
                }
            }
            "rename_object" => self.resolve(ed, args.get("object")).and_then(|i| {
                let name = args
                    .get("name")
                    .and_then(Value::as_str)
                    .ok_or("`name` must be a string")?;
                let uid = ed.doc.shapes[i].uid;
                self.structural(ed, |d| d.rename(i, name))
                    .map_err(|e| format!("{e:#}"))?;
                self.replan_soon(ed);
                let i = ed.doc
                    .shapes
                    .iter()
                    .position(|s| s.uid == uid)
                    .unwrap_or(i);
                Ok(ToolResult::json(&self.object_json(ed, i)))
            }),
            "align_objects" => self.tool_align(ed, args),
            "combine_shapes" => self.tool_combine(ed, args),
            "undo" => {
                if self.apply_history(ed, crate::editor::History::Undo) {
                    // (The names too, for the next call to go by.)
                    self.replan_soon(ed);
                    Ok(ToolResult::text("Undone."))
                } else {
                    Ok(ToolResult::text("Nothing to undo."))
                }
            }
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::Document;
    use crate::editor::History;

    #[test]
    fn disabling_pattern_only_overrides_the_group_on_reopen() {
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="40mm" height="40mm" viewBox="0 0 40 40">
            <g id="group_fill_needles=pattern">
                <rect id="a_motif=0:2+2:0+4:2+2:4+0:2" width="30" height="30" fill="red"/>
            </g></svg>"#;
        let read = |xml: &str| Document::from_svg(xml, "group", None).unwrap();
        let mut ed = Editor::new(read(svg));
        ed.planner.timed = false;
        let mut ws = Workspace::default();
        assert!(ed.doc.shapes[0].params.pattern_only());
        ws.tool_set_object(&mut ed, &json!({"object": 0, "pattern_only": false})).unwrap();
        let saved = read(&ed.doc.to_svg().unwrap());
        assert_eq!(saved.shapes[0].params.only_pattern, Some(false));
        ws.tool_set_object(&mut ed, &json!({"object": 0, "pattern_only": null})).unwrap();
        assert_eq!(ed.doc.shapes[0].params.only_pattern, None);
    }

    #[test]
    fn pattern_only_is_for_a_fill_with_a_motif_and_goes_with_it() {
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="40mm" height="40mm" viewBox="0 0 40 40">
            <rect id="a" width="30" height="30" fill="red"/></svg>"#;
        let mut ed = Editor::new(Document::from_svg(svg, "plain", None).unwrap());
        ed.planner.timed = false;
        ed.names = ed.doc.object_names();
        let mut ws = Workspace::default();
        let no = ws.tool_set_object(&mut ed, &json!({"object": 0, "pattern_only": true})).unwrap_err();
        assert!(no.contains("pattern_only"), "{no}");
        assert_eq!(ed.doc.shapes[0].params.only_pattern, None);
        let motif = json!([[[0, 2], [2, 0], [4, 2], [2, 4], [0, 2]]]);
        ws.tool_set_object(&mut ed, &json!({"object": 0, "motif": motif, "layout": "brick", "pattern_only": true}))
            .unwrap();
        let p = &ed.doc.shapes[0].params;
        assert!(p.motif.is_some() && p.layout.is_some() && p.pattern_only());
        // Taking the motif away takes what was only the pattern's with it.
        ws.tool_set_object(&mut ed, &json!({"object": 0, "motif": null})).unwrap();
        let p = &ed.doc.shapes[0].params;
        assert_eq!((p.motif.is_some(), p.layout, p.tile, p.only_pattern), (false, None, None, None));
    }

    #[test]
    fn a_pasted_style_brings_its_gradient_or_that_it_has_none() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="40mm" viewBox="0 0 60 40">
            <rect id="a_stops=own:0+ff0000:100" x="2" y="2" width="15" height="15" fill="#0000c8"/>
            <rect id="b" x="22" y="2" width="15" height="15" fill="#00a000"/>
            <rect id="c_satin" x="42" y="2" width="4" height="15" fill="#00a000"/></svg>"##;
        let mut ed = Editor::new(Document::from_svg(svg, "t", None).unwrap());
        let (blend, plain) = (ed.style_of(0).unwrap(), ed.style_of(1).unwrap());
        ed.paste_style(&[1, 2], &blend).unwrap();
        assert_eq!(ed.doc.shapes[1].params.stops, ed.doc.shapes[0].params.stops);
        assert_eq!(ed.doc.shapes[1].color, [0, 0, 200]);
        assert!(ed.doc.shapes[2].params.stops.is_none(), "a satin has none");
        ed.paste_style(&[1], &plain).unwrap();
        assert!(ed.doc.shapes[1].params.gradient().is_none());
    }

    #[test]
    fn a_satin_brush_is_set_told_and_pasted_with_the_style() {
        use crate::stitch::satin::SatinBrush;
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="40mm" height="40mm" viewBox="0 0 40 40">
            <path id="a_satin" d="M5 5L30 20" fill="none" stroke="#000" stroke-width="3"/>
            <path id="b_satin" d="M5 25L30 35" fill="none" stroke="#000" stroke-width="3"/></svg>"##;
        let mut ed = Editor::new(Document::from_svg(svg, "t", None).unwrap());
        ed.planner.timed = false;
        let mut ws = Workspace::default();
        ws.tool_set_object(&mut ed, &json!({"object":0,"satin_brush":"flat"})).unwrap();
        assert_eq!(ed.doc.shapes[0].params.satin_brush, Some(SatinBrush::Flat));
        assert!(ws.tool_set_object(&mut ed, &json!({"object":0,"satin_brush":"round nib"})).is_err());
        let style = ed.style_of(0).unwrap();
        ed.paste_style(&[1], &style).unwrap();
        assert_eq!(ed.doc.shapes[1].params.satin_brush, Some(SatinBrush::Flat));
        ws.tool_set_object(&mut ed, &json!({"object":0,"satin_brush":null})).unwrap();
        assert_eq!(ed.doc.shapes[0].params.satin_brush, None);
    }

    /// A flat or an oval brush's angle, as a calligraphy pen's: set, told,
    /// pasted with the style, kept in the file, and another brush's own
    /// once another is chosen.
    #[test]
    fn a_satin_brush_angle_is_set_told_saved_and_put_back_by_another_brush() {
        use crate::stitch::satin::SatinBrush;
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="40mm" height="40mm" viewBox="0 0 40 40">
            <path id="a_satin" d="M5 5L30 20" fill="none" stroke="#000" stroke-width="3"/>
            <path id="b_satin" d="M5 25L30 35" fill="none" stroke="#000" stroke-width="3"/></svg>"##;
        let mut ed = Editor::new(Document::from_svg(svg, "t", None).unwrap());
        ed.planner.timed = false;
        let mut ws = Workspace::default();
        let told = |ws: &mut Workspace, ed: &mut Editor| {
            ws.object_json(ed, 0)["settings"]["satin_brush_angle"].as_f64()
        };
        // (A round brush has no edge to hold.)
        assert!(ws.tool_set_object(&mut ed, &json!({"object":0,"satin_brush_angle":60})).is_err());
        assert_eq!(told(&mut ws, &mut ed), None);
        ws.tool_set_object(&mut ed, &json!({"object":0,"satin_brush":"flat"})).unwrap();
        assert_eq!(told(&mut ws, &mut ed), Some(45.0), "an italic pen's, to begin with");
        ws.tool_set_object(&mut ed, &json!({"object":0,"satin_brush_angle":60})).unwrap();
        assert_eq!(told(&mut ws, &mut ed), Some(60.0));
        assert_eq!(ed.doc.shapes[0].params.satin_brush_turn, Some(-15.0));
        let style = ed.style_of(0).unwrap();
        ed.paste_style(&[1], &style).unwrap();
        assert_eq!(ed.doc.shapes[1].params.satin_brush_angle(), Some(60.0));
        let saved = Document::from_svg(&ed.doc.to_svg().unwrap(), "t", None).unwrap();
        assert_eq!(saved.shapes[0].params.satin_brush_angle(), Some(60.0));
        // Both at once: the brush first, then its angle.
        ws.tool_set_object(&mut ed, &json!({"object":0,"satin_brush":"oval","satin_brush_angle":200})).unwrap();
        assert_eq!(told(&mut ws, &mut ed), Some(20.0));
        ws.tool_set_object(&mut ed, &json!({"object":0,"satin_brush":"flat"})).unwrap();
        assert_eq!(told(&mut ws, &mut ed), Some(45.0), "another brush, held its own way");
        ws.tool_set_object(&mut ed, &json!({"object":0,"satin_brush_angle":90})).unwrap();
        ws.tool_set_object(&mut ed, &json!({"object":0,"satin_brush_angle":null})).unwrap();
        assert_eq!(ed.doc.shapes[0].params.satin_brush_turn, None);
        assert_eq!(ed.doc.shapes[0].params.satin_brush, Some(SatinBrush::Flat));
    }

    #[test]
    fn fill_texture_preset_and_overrides_survive_save_and_undo() {
        use crate::stitch::fill::{FeatherPosition, FeatherSide, Texture};
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="30mm" height="30mm" viewBox="0 0 30 30">
            <rect id="patch" x="2" y="2" width="22" height="22"/></svg>"#;
        let mut ed = Editor::new(Document::from_svg(svg, "t", None).unwrap());
        ed.planner.timed = false;
        let mut ws = Workspace::default();
        ws.replan(&mut ed);
        let args = json!({"object":0,"texture":"fur","feather_side":"start","stagger":6,"feather_position":"outside"});
        assert!(ws.tool_set_object(&mut ed, &args).is_ok());
        ws.plan_now(&mut ed);
        let expected = Texture {
            side: FeatherSide::Start, stagger: 6, position: FeatherPosition::Outside, ..Texture::FUR
        };
        assert_eq!(ed.doc.shapes[0].params.fill_texture(), expected);
        let saved = ed.doc.to_svg().unwrap();
        let back = Document::from_svg(&saved, "t", None).unwrap();
        assert_eq!(back.shapes[0].params.fill_texture(), expected);
        let mut reopened = Editor::new(back);
        reopened.planner.timed = false;
        Workspace::default().replan(&mut reopened);
        let points = |d: &crate::design::Design| {
            d.blocks.iter().flat_map(|b| &b.runs).map(|r| r.pts.clone()).collect::<Vec<_>>()
        };
        assert!(!ed.design.blocks.is_empty());
        assert_eq!(points(&ed.design), points(&reopened.design));
        assert!(ws.apply_history(&mut ed, History::Undo));
        assert_eq!(ed.doc.shapes[0].params.fill_texture(), Texture::STANDARD);
        assert!(ws.tool_set_object(&mut ed, &json!({"object":0,"feather_side":"wrong"})).is_err());
        assert!(ws.tool_set_object(&mut ed, &json!({"object":0,"feather_position":"wrong"})).is_err());
    }

    /// A drawn line, open or not, can be made a fill: it's closed into a
    /// filled shape in its thread and place, and sewn.
    #[test]
    fn an_open_line_made_a_fill_is_filled() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="30mm" viewBox="0 0 60 30">
            <rect id="a" x="2" y="2" width="12" height="12" fill="#c03030"/>
            <path id="line" d="M20 5 C30 0 40 10 45 25" fill="none" stroke="#3030c0" stroke-width="1"/>
            <rect id="b" x="48" y="2" width="8" height="8" fill="#30c030"/>
        </svg>"##;
        let mut ed = Editor::new(Document::from_svg(svg, "t", None).unwrap());
        ed.planner.timed = false;
        let mut ws = Workspace::default();
        ws.replan(&mut ed);
        let line = ed.doc.shapes.iter().position(|s| matches!(s.geometry, Geometry::Stroke { .. })).unwrap();
        let o = ws.object_json(&ed, line);
        assert!(o["kinds_once_filled"].as_array().unwrap().iter().any(|k| k == "fill"));
        ed.set_selection(&[line]);
        let r = run_tool_caught(&mut Core { ws: &mut ws, ed: &mut ed }, "set_object", &json!({ "object": line, "kind": "fill" }));
        assert!(!r.is_error, "{:?}", r.content.first().map(|c| match c { Content::Text(t) => t.clone(), _ => String::new() }));
        ws.plan_now(&mut ed);
        let s = &ed.doc.shapes[line];
        assert!(matches!(s.geometry, Geometry::Fill { .. }), "it's a filled shape now");
        assert_eq!(s.params.kind, Some(Kind::Fill));
        assert_eq!(s.color, [0x30, 0x30, 0xc0], "its thread kept");
        assert_eq!(ed.doc.shapes.len(), 3, "in place of the line, not beside it");
        assert_eq!(ed.sel_indices(), vec![line], "and selected, as the line was");
        assert!(ed.design.per_shape[line] > 0, "and sewn");
        assert!(ws.apply_history(&mut ed, History::Undo), "one undo step");
        assert!(matches!(ed.doc.shapes[line].geometry, Geometry::Stroke { .. }), "the line again");
    }

    #[test]
    fn a_call_that_fails_changes_nothing_and_one_that_works_is_one_undo_step() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="30mm" viewBox="0 0 60 30">
            <path id="line" d="M20 5 C30 0 40 10 45 25" fill="none" stroke="#3030c0" stroke-width="1"/>
            <rect id="petal" x="2" y="2" width="12" height="12" fill="#c03030"/>
            <path id="sq" d="M48 2 h9 v9 h-9 Z" fill="#30c030"/>
        </svg>"##;
        let mut ed = Editor::new(Document::from_svg(svg, "t", None).unwrap());
        ed.planner.timed = false;
        let mut ws = Workspace::default();
        ws.replan(&mut ed);
        let run = |ws: &mut Workspace, ed: &mut Editor, tool: &str, args: &Value| {
            let r = run_tool_caught(&mut Core { ws, ed }, tool, args);
            (!r.is_error, text_of(&r))
        };
        // Something to undo and something to redo.
        for angle in [10.0, 20.0] {
            assert!(run(&mut ws, &mut ed, "set_object", &json!({ "object": "petal", "angle": angle })).0);
        }
        assert!(ws.apply_history(&mut ed, History::Undo));
        ws.plan_now(&mut ed);
        ed.set_selection(&[1]);
        let was = |ed: &Editor| {
            (ed.doc.to_svg().unwrap(), ed.undo.len(), ed.redo.len(), ed.sel_indices(), ed.design.stitch_count())
        };
        let before = was(&ed);
        // Each fails after it has changed something: the line is filled
        // before its angle is read, the petal is done before the line,
        // the square's outline is gone before it's found to be missing.
        let fails = [
            ("set_object", json!({ "object": "line", "kind": "fill", "angle": "steep" })),
            ("set_object", json!({ "object": "line", "kind": "ripple", "hidden": false })),
            ("batch", json!({ "atomic": false, "steps": [
                { "tool": "set_object", "arguments": { "objects": ["petal", "line"], "direction_mm": "arc" } },
            ] })),
            ("edit_path", json!({ "object": "sq", "edits": [
                { "op": "add_subpath", "points_mm": [[9, -9], [-7, 4]], "closed": false },
                { "op": "delete_subpath", "subpath": 1 },
            ] })),
        ];
        for (tool, args) in &fails {
            let (ok, said) = run(&mut ws, &mut ed, tool, args);
            assert!(!ok, "{args} was taken: {said}");
            assert_eq!(was(&ed), before, "{args} left a change behind ({said})");
        }
        // Steps before the one that failed stay, in a batch that says so.
        let steps = json!({ "atomic": false, "steps": [
            { "tool": "set_object", "arguments": { "object": "petal", "angle": 33 } },
            { "tool": "set_object", "arguments": { "object": "line", "kind": "fill", "angle": "steep" } },
        ] });
        assert!(!run(&mut ws, &mut ed, "batch", &steps).0);
        assert_eq!(ed.doc.shapes[1].params.angle, Some(33.0));
        assert!(matches!(ed.doc.shapes[0].geometry, Geometry::Stroke { .. }));
        assert!(ws.apply_history(&mut ed, History::Undo));
        // The line filled and its angle set: one step, with a full history
        // too, where the oldest step goes for the new one.
        ed.undo.resize_with(crate::editor::history::UNDO_STEPS, Document::empty);
        let doc = ed.doc.clone();
        ed.undo[0] = doc.clone();
        for (tool, args) in &fails {
            assert!(!run(&mut ws, &mut ed, tool, args).0);
            assert_eq!(ed.undo.len(), crate::editor::history::UNDO_STEPS);
            assert_eq!(ed.undo[0].shapes.len(), 3, "the oldest step is still there");
        }
        let (ok, said) = run(&mut ws, &mut ed, "set_object", &json!({ "object": "line", "kind": "fill", "angle": 45 }));
        assert!(ok, "{said}");
        assert_eq!(ed.doc.shapes[0].params.angle, Some(45.0));
        assert_eq!(ed.undo.len(), crate::editor::history::UNDO_STEPS);
        assert!(ws.apply_history(&mut ed, History::Undo));
        assert_eq!(ed.doc.to_svg().unwrap(), doc.to_svg().unwrap());
    }

    #[test]
    fn an_argument_of_the_wrong_kind_is_refused_and_a_harmless_variation_isnt() {
        let object = json!({ "oneOf": [{ "type": "integer" }, { "type": "string" }] });
        let specs = json!([{ "name": "trim", "inputSchema": { "type": "object", "properties": {
            "dry_run": { "type": "boolean" },
            "angle": { "type": ["number", "null"] },
            "rows": { "type": "integer" },
            "name": { "type": "string" },
            "objects": { "oneOf": [{ "type": "integer" }, { "type": "string" }, { "type": "array", "items": object }] },
            "edits": { "type": "array", "items": { "type": "object", "properties": {
                "point": { "type": "integer" },
                "to_mm": { "type": "array", "items": { "type": "number" } },
            } } },
        } } }]);
        let check = |args: Value| check_args(&specs, "trim", &args);
        for (args, why) in [
            (json!({ "dry_run": "true" }), "`dry_run` must be true or false, not \"true\""),
            (json!({ "dry_run": 1 }), "`dry_run` must be true or false, not 1"),
            (json!({ "angle": "45" }), "`angle` must be a number, not \"45\""),
            (json!({ "rows": 2.5 }), "`rows` must be a whole number, not 2.5"),
            (json!({ "name": ["a"] }), "`name` must be text, not a list"),
            (json!({ "objects": true }), "`objects` must be a whole number, text or a list, not true"),
            (json!({ "objects": ["a", 1.5] }), "`objects[1]` must be a whole number or text, not 1.5"),
            (json!({ "edits": { "point": 1 } }), "`edits` must be a list, not an object"),
            (json!({ "edits": [{ "point": 1 }, { "point": "2" }] }), "`edits[1].point` must be a whole number, not \"2\""),
            (json!({ "edits": [{ "to_mm": [1, "2"] }] }), "`edits[0].to_mm[1]` must be a number, not \"2\""),
        ] {
            assert_eq!(check(args), Err(format!("trim: {why}")));
        }
        // Left out by saying null, and whole numbers written as 3.0 (what
        // counts in whole numbers doesn't read those).
        let sent = json!({ "dry_run": null, "angle": 45.0, "rows": 3.0, "name": null, "objects": [0.0, "a"],
            "edits": [{ "point": 2.0, "to_mm": [1.0, -2] }] });
        let read = check(sent).unwrap();
        assert_eq!(read["rows"].as_u64(), Some(3));
        assert_eq!(read["objects"][0].as_u64(), Some(0));
        assert_eq!(read["edits"][0]["point"].as_u64(), Some(2));
        assert_eq!((read["angle"].as_f64(), read["dry_run"].is_null()), (Some(45.0), true));
        assert!(check(json!({ "objects": "all" })).is_ok());
        assert_eq!(check(Value::Null), Ok(json!({})));
        // What an earlier step of a batch is to fill in isn't known yet.
        let step = json!({ "rows": "$0.rows", "objects": ["$0.name"], "name": "$$5" });
        assert!(check(step.clone()).is_err());
        assert!(check(without_refs(&step)).is_ok());
    }

    #[test]
    fn names_that_differ_only_in_capitals_are_different_objects() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="30mm" viewBox="0 0 60 30">
            <rect id="A" x="2" y="2" width="5" height="5" fill="#c03030"/>
            <rect id="a" x="10" y="2" width="5" height="5" fill="#c03030"/>
            <rect id="Leaf_vein" x="18" y="2" width="5" height="5" fill="#c03030"/>
            <g id="Pair"><rect id="p1" x="2" y="12" width="5" height="5"/><rect id="p2" x="10" y="12" width="5" height="5"/></g>
            <g id="pair"><rect id="p3" x="18" y="12" width="5" height="5"/><rect id="p4" x="26" y="12" width="5" height="5"/></g>
        </svg>"##;
        let mut ed = Editor::new(Document::from_svg(svg, "t", None).unwrap());
        ed.planner.timed = false;
        let mut ws = Workspace::default();
        ws.replan(&mut ed);
        let find = |ws: &Workspace, ed: &Editor, name: &str| ws.resolve(ed, Some(&json!(name)));
        assert_eq!(find(&ws, &ed, "A"), Ok(0));
        assert_eq!(find(&ws, &ed, "a"), Ok(1));
        // (As it's written in an id, with its settings.)
        assert_eq!(find(&ws, &ed, "a_fill"), Ok(1));
        // Capitals only matter where there's a choice.
        assert_eq!(find(&ws, &ed, "leaf VEIN"), Ok(2));
        assert_eq!(find(&ws, &ed, "LEAF_VEIN"), Ok(2));
        assert_eq!(ws.group_called(&ed, "pair").as_deref(), Ok("pair"));
        assert_eq!(ws.group_called(&ed, "Pair").as_deref(), Ok("Pair"));
        assert!(ws.group_called(&ed, "PAIR").is_err());
        let run = |ws: &mut Workspace, ed: &mut Editor, tool: &str, args: Value| {
            let r = run_tool_caught(&mut Core { ws, ed }, tool, &args);
            assert!(!r.is_error, "{}", text_of(&r));
        };
        run(&mut ws, &mut ed, "delete_object", json!({ "object": "a" }));
        assert_eq!(ed.names[..2], ["A", "Leaf vein"]);
        // With neither asked for exactly, it isn't guessed.
        ws.apply_history(&mut ed, History::Undo);
        run(&mut ws, &mut ed, "rename_object", json!({ "object": 0, "name": "Oak" }));
        run(&mut ws, &mut ed, "rename_object", json!({ "object": 1, "name": "oak" }));
        let no = find(&ws, &ed, "OAK").unwrap_err();
        assert!(no.contains("Oak, oak"), "{no}");
    }

    #[test]
    fn failed_plural_set_object_preserves_redo_and_null_objects_falls_through() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="30mm" viewBox="0 0 60 30">
            <rect id="a" x="2" y="2" width="12" height="12" fill="#c03030"/>
            <rect id="b" x="20" y="2" width="12" height="12" fill="#3030c0"/>
        </svg>"##;
        let mut ed = Editor::new(Document::from_svg(svg, "t", None).unwrap());
        ed.planner.timed = false;
        let mut ws = Workspace::default();
        ws.replan(&mut ed);
        // Make one edit and undo it so `redo` has 1 step.
        ws.structural(&mut ed, |d| {
            d.shapes[0].params.angle = Some(15.0);
            Ok(())
        })
        .unwrap();
        assert!(ws.apply_history(&mut ed, History::Undo));
        assert_eq!(ed.redo.len(), 1);

        // Plural `set_object` where the 2nd object fails: must roll back and keep `redo`!
        let r = run_tool_caught(
            &mut Core { ws: &mut ws, ed: &mut ed },
            "set_object",
            &json!({ "objects": ["a", "b"], "kind": "photo" }),
        );
        assert!(r.is_error, "photo on rect must fail");
        assert_eq!(ed.redo.len(), 1, "failed plural set_object must not wipe redo");

        // `"objects": null` with `"object": "a"` should treat `objects` as absent.
        let r = run_tool_caught(
            &mut Core { ws: &mut ws, ed: &mut ed },
            "set_object",
            &json!({ "object": "a", "objects": null, "angle": 30 }),
        );
        assert!(!r.is_error, "null objects should fall through: {}", text_of(&r));
        assert_eq!(ed.doc.shapes[0].params.angle, Some(30.0));
    }
}

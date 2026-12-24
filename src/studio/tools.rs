//! MCP tools: the catalogue the studio serves (`tool_specs`), the
//! instructions, and the window's own tools (`window_tool_now`: tabs,
//! files, the machine, teaching, notes, variants, choices). The document
//! tools and how a call runs are the core's (`zigzag::editor::tools::agent`).

use crate::app::{HOOPS, Studio};
use crate::mcp::ToolResult;
#[allow(unused_imports)]
pub use zigzag::editor::tools::agent::*;
use serde_json::{Value, json};
use std::path::PathBuf;
use zigzag::document::Document;
use zigzag::formats::preview::Art;
use zigzag::geom::P;
use zigzag::params::FABRICS;

pub const INSTRUCTIONS: &str = "ZigZag is a machine-embroidery editor showing live documents on a hoop, one per tab; the tools work on the one in front (list_documents, switch_document, new_document). \
Coordinates are millimetres from the hoop center (+x right, +y down). The person watching sees every change, and each tool call is one undo step. \
Typical flow: get_design → add_svg (any SVG artwork) and add_text (lettering) → transform_objects to size and place → set_object to choose stitch types → render_preview to look at the stitches (artwork: true shows the drawing itself; region or object zooms in on details) → review_design (cost to sew and clarity, with what to fix) → check_design. Changes that are the person's to decide (how it looks against what it costs to sew) go to them as offer_choices, a question they answer with a click → save, or export (machine file or html worksheet). \
Where a tool takes `objects` as one name or a list, \"all\" is every object; set_object takes `objects` too, to change several the same way at once (delete_object takes a list). combine_shapes is Illustrator's Pathfinder: it merges or cuts filled shapes (unite, minus_front, intersect, exclude, minus_back) or divides, trims, merges, crops or outlines them, so overlapping shapes aren't sewn twice or under one another. get_design's `selected` is what the person has selected on the canvas: what they mean by \"this\". \
The person may want to learn to do a thing themselves, not only have it done: when they ask how, or where something is, gui_guide says which tool, menu command, panel row and key does it by hand (and what each of these tools is by hand), so tell them that, and do it for them only if they ask. \
To show them rather than tell them, teach carries the steps out in the window with a pointer of its own, as a lesson they can play, pause and step through; when their message says teaching mode is on, answer what they ask with a lesson (teach) instead of making the change with the editing tools. \
Stitch types: fill (tatami rows; areas wider than ~7 mm), satin (glossy zigzag columns 1–7 mm wide; works on strokes, and on narrow filled shapes like letters, bars and rings), run (thin running stitch for details), \
contour (rows following the outline inward), blanket (E-stitch edge), couching (yarn held down by small triangles, sewn with Brother's couching foot \"Y\"; a machine stop before each line), applique (placement line, stop, tack-down, stop, satin cover) and manual (every path point is a needle point). \
Settings can also be preset in SVG element ids, e.g. id=\"logo_fill_a=45\" or id=\"border_satin_w=2\". \
Groups are how the person selects and moves a part of the design as one thing (a click takes the whole group), and how the Layers list reads: put together only the objects that make one thing (a flower's petals, a bridge's towers and cables, the two waves of a wave mark), each in a <g> with an id that names it (id=\"bridge\"); leave everything else out of groups, and never wrap a whole drawing, or a background with what's drawn on it, in one. get_design gives each object's `group` (its name, or its id where it has none); group_objects and ungroup_objects change them afterwards. \
An object is named for its id without the settings (id=\"Face_mask_fill\" is \"Face mask\"); name it to a tool by that name, by the id, or by its index. \
list_machines and set_document's machine set a document up for a machine: its hoop, the file it reads, its shortest stitch and its lock stitches. \
Hat designs are small (about 50 × 50 mm on the front of a cap): keep satin columns under 7 mm wide, letters at least 5 mm tall, and details at least 1.5 mm. \
open_file also opens machine files (pes, pec, dst, exp, jef, vp3, zhs, cse) as manual stitches; place_file adds one to the open design instead, at its real size, as one group named after the file. \
trace_image turns a logo (PNG, JPEG, WebP, GIF, BMP or TIFF) into shapes (snap colors to Brother or Janome threads with `threads`). simplify_design makes the whole design quicker to sew (fewer threads, no details too small to sew, fewer trims; try it with dry_run first to see what it comes to). add_outline gives a filled shape an outline (a running stitch, or satin) that is an object of its own, named \"<shape> (outline)\", with its own thread and stitch type. round_corners softens sharp corners, which stitch more cleanly; simplify takes extra points out of outlines (traced ones especially) and clean_up removes stray points, objects too small to sew and extra points across the design. \
A fill's rows can follow a line instead of one angle (set_object direction_mm: your own points across it, or \"follow\" for the middle of the shape), which shades a leaf, a petal or a ribbon the way it bends. A stroke wider than satin goes (8 mm) is sewn in turning rows; narrow_to_satin draws it in to one satin stitch. duplicate_objects with order front or back lays a copy exactly over or under its original (an outline over a shape, an appliqué's layers). distort is Illustrator's Distort & Transform (roughen, zig-zag, twist, pucker-bloat, tweak, free-distort, transform with copies), kept live so it can be changed or taken off again. get_stitches and edit_stitches read and move single needle points (a stitch that lands badly), after which that object is sewn exactly as edited until its shape or a stitch setting changes: get_design marks it stitches_edited_by_hand, and the person may have edited it that way themselves, so ask before changing such an object's shape or settings. \
To make satin stitching cleaner: measure_stitching counts what shows (stitches outside the shape, bare cloth, crowded needle points, seams, piled satin, travel in sight, trims); change one thing (a letter's corners with set_object cut or mitred, its zigzag with even, its lean, underlay or pull; or break_into_columns and then move_object to reorder the columns and edit_path to move a rail's points or add, move or delete a rung, reading them first with get_path); measure again passing the first result's measures as `before`, keep the change if the verdict is better and undo it if it's worse; and look at render_preview, which sees what the numbers don't. Text is made shapes with create_outlines before its columns or points can be changed. Before breaking a shape into columns, duplicate it and set the copy's kind to skip, to pass as measure_stitching's `within` (the outline the columns are held to); delete the copy when done. \
Use batch to make several changes in one call: it is all or nothing and one undo step, each step is {\"tool\": name, \"arguments\": {…}}, and later steps can use earlier results (\"$0.added.0.name\"). \
The person can pin numbered notes on the canvas to show where they mean: get_annotations reads them (render_preview draws them too), and resolve_note marks one done with a word on what you did. \
To save trims where it won't be seen, set_document's blend_mm sews across gaps where the thread is close in color to what it crosses (its own thread, a lighter or darker one, or cloth of its color) and cuts where it would stand out; it needs preview_color to be the cloth's real color. review_design tries it and says what it saves. \
To save a particular trim by hand, get_cuts lists each cut with its two ends, what a straight line between them would lie on, and the way round that shows least (least_seen_way); set_object's route_mm on the object the thread begins again on sews it that way instead (pass the way's way_mm, or your own points): keep it where it hides (on or beside something in a like color), leave a cut that has no such way, and look at what you routed close up with render_preview after. \
To offer the person a choice (when they ask for options, alternatives or a few versions), make versions to compare side by side with the original: start_variants, then for each version make its changes and call save_variant with a short label (it keeps the version and puts the original back for the next); show_comparison shows them again or puts them away. \
Tools that change the design return the whole object or document; pass terse: true (on a tool, or on a batch for all its steps) for a short answer instead: ok, the names of objects added, and new_problems, the design problems that weren't there before.";

/// The way out every card of choices ends with.
const KEEP: &str = "Keep it as it is";

/// The choice of all of a card's changes at once.
const ALL: &str = "Do all of these";

/// Whether a card's changes can all be made together: none sets a
/// document setting, or an object's setting, that another sets otherwise
/// (and none changes an object another reshapes or removes).
fn combinable(choices: &[crate::agent::Choice]) -> bool {
    let mut set: Vec<(String, Value, usize)> = Vec::new();
    // The objects each choice touches at all, and the ones it reshapes,
    // removes or otherwise changes as a whole.
    let mut touched: Vec<(String, usize)> = Vec::new();
    let mut whole: Vec<(String, usize)> = Vec::new();
    for (k, c) in choices.iter().enumerate() {
        for st in c.steps.as_array().into_iter().flatten() {
            let tool = st["tool"].as_str().unwrap_or("");
            let args = st["arguments"].as_object().cloned().unwrap_or_default();
            // (A step that uses an earlier step's result counts its steps
            // from its own choice's first: put after another's, it would
            // take that one's.)
            if args
                .values()
                .any(|v| v.to_string().contains("\"$") && !v.to_string().contains("\"$$"))
            {
                return false;
            }
            let mut objects: Vec<String> = args
                .get("object")
                .map(|o| o.to_string())
                .into_iter()
                .collect();
            match args.get("objects") {
                Some(Value::Array(a)) => objects.extend(a.iter().map(|o| o.to_string())),
                Some(o) => objects.push(o.to_string()),
                None => {}
            }
            let all = tool != "set_object" && tool != "set_document";
            for o in &objects {
                let other = |list: &[(String, usize)]| list.iter().any(|(x, n)| x == o && *n != k);
                if other(&whole) || (all && other(&touched)) {
                    return false;
                }
                touched.push((o.clone(), k));
                if all {
                    whole.push((o.clone(), k));
                }
            }
            let object = args
                .get("object")
                .map(|o| o.to_string())
                .unwrap_or_default();
            let targets: Vec<(String, Value)> = match tool {
                "set_document" | "set_object" => args
                    .iter()
                    .filter(|(key, _)| !matches!(key.as_str(), "object" | "terse"))
                    .map(|(key, v)| (format!("{tool}/{object}/{key}"), v.clone()))
                    .collect(),
                // Anything else on an object: that object, all of it.
                _ => vec![(format!("{tool}/{object}"), Value::Null)],
            };
            for (t, v) in targets {
                match set.iter().find(|x| x.0 == t) {
                    Some(x) if x.2 != k && (x.1 != v || v.is_null()) => return false,
                    Some(_) => {}
                    None => set.push((t, v, k)),
                }
            }
        }
    }
    true
}

/// The `tools/list` result.
/// The tools the teacher is given (see `agent::Role`): the ones that
/// read the design, the guide to the app by hand, and `teach`. The teacher
/// edits through the same interface as the learner during playback.
pub fn teacher_tool(name: &str) -> bool {
    matches!(
        name,
        "get_design"
            | "get_path"
            | "get_stitches"
            | "get_svg"
            | "get_cuts"
            | "get_annotations"
            | "render_preview"
            | "check_design"
            | "review_design"
            | "measure_stitching"
            | "list_fonts"
            | "list_machines"
            | "list_documents"
            | "gui_guide"
            | "teach"
            | "reference_shapes"
            | "make_picture"
    )
}

/// Why the Agent panel's agent in `role` isn't given the tool `name`, if
/// it isn't. The teacher demonstrates changes through lessons, and only
/// the work agent gets direct editing tools.
pub fn role_refuses(role: crate::agent::Role, name: &str) -> Option<String> {
    use crate::agent::Role;
    match role {
        Role::Work if name == "teach" => Some(
            "Lessons are the teacher's work, another agent with a conversation of its own: you have no teach tool. If the person may want to be shown how, ask with ask_teach_or_do (Teach me goes to the teacher); otherwise make the change, or say in words how it's done by hand (gui_guide)."
                .into(),
        ),
        Role::Work if name == "make_picture" => Some(
            "Pictures are made for lessons, by the teacher: you have no make_picture tool. To use a picture in the design, ask the person for one (a file you can trace with trace_image)."
                .into(),
        ),
        Role::Teacher if !teacher_tool(name) => Some(format!(
            "You're the teacher: you demonstrate through real lesson steps, and {name} isn't among your tools (it's the work agent's). Show the step in a lesson (teach), or tell the person that the work agent does it for them with teaching mode off."
        )),
        _ => None,
    }
}

/// Who a tool call comes from: what it may use follows from that
/// (asked before every tool runs, a batch's steps included: see
/// `Agent::refuses`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Caller {
    /// An agent on this computer connected to the studio's MCP server
    /// (or the window itself): every tool.
    #[default]
    Local,
    /// One of the Agent panel's two agents: its role's tools.
    Panel(crate::agent::Role),
    /// An agent elsewhere, its calls relayed through zigzag.diy, with
    /// what the person allowed it (see [`remote_tool`]).
    Remote(Scope),
}

/// What the person allowed an agent elsewhere to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// Look at the design, check it and preview it.
    Read,
    /// That, and change it.
    Edit,
}

impl Caller {
    /// Why this caller may not use the tool `name`, if it may not.
    pub fn refuses(self, name: &str) -> Option<String> {
        match self {
            Caller::Local => None,
            Caller::Panel(role) => role_refuses(role, name),
            Caller::Remote(scope) => remote_refuses(scope, name),
        }
    }
}

/// Whether an agent elsewhere with `scope` may use the tool `name`. An
/// allowlist: a new tool stays for agents on this computer until it's
/// added here. Never, whatever the scope: anything given a path on this
/// computer (open_file, save, export, export_names, export_sizes, place_file,
/// trace_image, reference_shapes), the machine (send_to_machine,
/// send_to_skitch, machine_status), the cards that wait for someone at
/// the window (offer_choices, ask_teach_or_do), and teach and
/// make_picture.
pub fn remote_tool(scope: Scope, name: &str) -> bool {
    let reads = matches!(
        name,
        "get_design"
            | "get_svg"
            | "get_path"
            | "get_stitches"
            | "get_cuts"
            | "get_annotations"
            | "render_preview"
            | "check_design"
            | "review_design"
            | "measure_stitching"
            | "compare_original"
            | "list_fonts"
            | "list_machines"
            | "list_documents"
            | "gui_guide"
            // (Each of its steps is asked about on its own.)
            | "batch"
    );
    let edits = matches!(
        name,
        "add_svg"
            | "set_object"
            | "delete_object"
            | "rename_object"
            | "group_objects"
            | "ungroup_objects"
            | "align_objects"
            | "combine_shapes"
            | "move_object"
            | "transform_objects"
            | "duplicate_objects"
            | "add_text"
            | "edit_text"
            | "switch_document"
            | "new_document"
            | "group_colors"
            | "set_document"
            | "resolve_note"
            | "make_editable"
            | "set_part"
            | "start_variants"
            | "save_variant"
            | "show_comparison"
            | "select"
            | "undo"
            | "redo"
            | "add_outline"
            | "break_into_columns"
            | "break_apart_applique"
            | "add_applique_around"
            | "create_outlines"
            | "convert_trace"
            | "edit_path"
            | "narrow_to_satin"
            | "distort"
            | "edit_stitches"
            | "round_corners"
            | "simplify"
            | "clean_up"
            | "simplify_design"
            | "fix_issues"
    );
    reads || (edits && scope == Scope::Edit)
}

/// Why an agent elsewhere with `scope` isn't given the tool `name`, if
/// it isn't.
pub fn remote_refuses(scope: Scope, name: &str) -> Option<String> {
    if remote_tool(scope, name) {
        None
    } else if scope == Scope::Read && remote_tool(Scope::Edit, name) {
        Some(format!(
            "{name} changes the design, and the person allowed you only to look at it. Say what you'd change; they can connect you again with editing allowed."
        ))
    } else {
        Some(format!(
            "{name} isn't given to agents working from elsewhere: it reaches files or the embroidery machine on the person's computer, or waits for them at the window."
        ))
    }
}

/// Why an agent elsewhere with `scope` isn't answered this call, if it
/// isn't: [`remote_refuses`], and what a tool it has may not be asked.
/// gui_guide's screen topic reads the whole window (the account, file
/// names, the Agent panel's chat), not the design it was let in to.
pub fn remote_refuses_call(scope: Scope, name: &str, args: &Value) -> Option<String> {
    remote_refuses(scope, name).or_else(|| {
        (name == "gui_guide" && args.get("topic").and_then(Value::as_str) == Some("screen")).then(|| {
            "gui_guide's screen topic isn't given to agents working from elsewhere: it reads the person's window, not the design. get_design and render_preview show the design.".to_string()
        })
    })
}

/// The tool list as an agent elsewhere with `scope` is given it.
pub fn remote_specs(tools: &Value, scope: Scope) -> Value {
    let list = tools.as_array().cloned().unwrap_or_default();
    Value::Array(
        list.into_iter()
            .filter(|t| t["name"].as_str().is_some_and(|n| remote_tool(scope, n)))
            .collect(),
    )
}

/// The tool list as the panel's agent in `role` is given it (all of it,
/// for an agent that isn't the panel's): the teacher's tools alone for the
/// teacher, and for the work agent every tool but `teach`, the card that
/// asks Teach me or Do it worded for an agent that doesn't teach.
pub fn specs_for(tools: &Value, role: Option<crate::agent::Role>) -> Value {
    use crate::agent::Role;
    let Some(role) = role else { return tools.clone() };
    let list = tools.as_array().cloned().unwrap_or_default();
    Value::Array(
        list.into_iter()
            .filter(|t| t["name"].as_str().is_some_and(|n| role_refuses(role, n).is_none()))
            .map(|mut t| {
                if role == Role::Work
                    && t["name"] == "ask_teach_or_do"
                    && let Some(d) = t["description"].as_str()
                {
                    t["description"] = d
                        .replace("go straight to teach", "such a message goes to the teacher, another agent, and not to you; if one reaches you all the same, this card is the way to the teacher, so ask with it")
                        .replace(
                            "Teach me (show it with teach) or Do it (make the change with the tools)",
                            "Do it (make the change with the tools). If they choose Teach me, the teacher, another agent with its own conversation, takes it from there: you aren't asked to show it",
                        )
                        .into();
                }
                t
            })
            .collect(),
    )
}

/// The sentence of [`INSTRUCTIONS`] on lessons, which an agent with the
/// `teach` tool is given.
const TEACH_SENTENCE: &str = "To show them rather than tell them, teach carries the steps out in the window with a pointer of its own, as a lesson they can play, pause and step through; when their message says teaching mode is on, answer what they ask with a lesson (teach) instead of making the change with the editing tools. ";

/// The server's instructions as the panel's agent in `role` is given them.
pub fn instructions_for(instructions: &str, role: Option<crate::agent::Role>) -> String {
    use crate::agent::Role;
    match role {
        None => instructions.to_string(),
        Some(Role::Work) => instructions.replace(
            TEACH_SENTENCE,
            "Showing them how in the window, as a lesson, is another agent's work (ZigZag's teacher, which has its own conversation with the person): you have no tool for it. ask_teach_or_do asks which they'd like. ",
        ),
        Some(Role::Teacher) => "ZigZag is a machine-embroidery editor showing live documents on a hoop, one per tab. You are its teacher: your tools read the document in front (get_design and the rest), say how the app is used by hand (gui_guide) and give a lesson (teach), which is carried out in the window with a pointer of its own as the person watches. These actions edit the active design unless you request practice on a copy. Answer explanatory questions without applying a fix. Coordinates are millimetres from the hoop center (+x right, +y down). get_design's `selected` is what the person has selected on the canvas: what they mean by \"this\"."
            .to_string(),
    }
}

/// Cached tool specs (`tool_specs()` built once per process).
pub fn cached_tool_specs() -> &'static Value {
    static SPECS: std::sync::OnceLock<Value> = std::sync::OnceLock::new();
    SPECS.get_or_init(tool_specs)
}

pub fn tool_specs() -> Value {
    let fabrics: Vec<&str> = FABRICS.iter().map(|f| f.id).collect();
    let hoops: Vec<&str> = HOOPS.iter().map(|h| h.0).collect();
    let mut tools = vec![
        json!({
            "name": "get_design",
            "description": "Describe the current document: every object (index, name, the `group` it's in if any (its name, or its id where it has none), stitch type, color, position and size in mm, effective settings, stitch count, problems; `prompt`, where it has one, is the place in `prompts` of the request it was made for), what's selected, design stats, fabric, hoop and options.",
            "inputSchema": { "type": "object", "properties": {} },
            "annotations": { "readOnlyHint": true }
        }),
        json!({
            "name": "add_svg",
            "description": "Add SVG artwork to the canvas (or replace the document). Every filled shape and stroke becomes an object; fills default to fill stitch, strokes to satin (≥1 mm) or run. Settings in element ids apply (e.g. id=\"leaf_satin\"). Group with <g id=\"name\"> only shapes that are parts of one thing, and name each group for it; don't put unrelated shapes (a background and what's on it, the whole drawing) in one <g>. A satin can be given as its two edges: one stroked path (any stroke width, id with satin) whose two longest subpaths are the column's rails, with any shorter subpaths crossing both as rungs that keep the rails in step and set which way the stitches run, e.g. d=\"M4 10 C12 2 28 2 36 10 M4 10 C12 18 28 18 36 10 M14 5 L18 15\". By default the artwork keeps its own size (viewBox units scaled by width/height attributes, else 1 unit = 1 px) and is centered on the hoop.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "svg": { "type": "string", "description": "A complete <svg> document." },
                    "x_mm": { "type": "number", "description": "Center of the artwork, mm right of the hoop center. Default 0." },
                    "y_mm": { "type": "number", "description": "Center of the artwork, mm below the hoop center. Default 0." },
                    "width_mm": { "type": "number", "description": "Scale the artwork to this width." },
                    "height_mm": { "type": "number", "description": "Scale the artwork to this height (with width_mm: fit inside both)." },
                    "replace": { "type": "boolean", "description": "Start a new document with only this artwork, keeping the document settings (fabric, hoop, machine, preview color). Default false." }
                },
                "required": ["svg"]
            }
        }),
        with_more_props(json!({
            "name": "set_object",
            "description": "Change how an object is stitched. Omitted fields stay as they are; pass null to reset a field to the fabric's default. An object listed with `stitches_edited_by_hand` has needle points its maker moved one by one: changing a stitch setting or its outline makes its stitches again and loses those edits (its color, order, trims and stops don't), so ask first.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "object": obj_schema(),
                    "objects": { "description": "In place of `object`: several objects to change the same way, in one undo step (a list of indexes or names, or \"all\").", "oneOf": [{ "type": "integer" }, { "type": "string" }, { "type": "array", "items": { "oneOf": [{ "type": "integer" }, { "type": "string" }] } }] },
                    "cell_mm": { "type": ["number", "null"], "description": "Cross stitch: the size of each X's cell (1 to 10)." },
                    "fade": { "type": ["number", "null"], "description": "Fill: fades it across the shape, at right angles to its rows. Percent, 0 to 100 (0: no fade): the rows open up from the fill's spacing on one side to bare cloth on the other at 100 (50 ends at twice the spacing). Negative: from the other side. What's sewn under it shows through the open rows, so a darker or lighter shape laid on a base fill and faded reads as soft shading (shaded fills, a gradient); with nothing under it, cloth shows: a traced shape that sits in a hole of its base needs the base made whole beneath it first (combine_shapes unite of the base with a copy of it, the result set back to the base's color), never a separate layer of patches, which is cut to and from at every one. It sews without underlay and without a pattern." },
                    "kind": { "type": "string", "enum": ["fill", "satin", "run", "contour", "blanket", "couching", "applique", "meander", "ripple", "cross", "tartan", "motif", "photo", "manual", "skip"] },
                    "angle": { "type": ["number", "null"], "description": "Fill row direction in degrees (0 = horizontal, 90 = vertical). A fill's direction line goes round with it: an arc, peak or wave laid again at the new angle, any other line turned about the middle of its ends." },
                    "spacing_mm": { "type": ["number", "null"], "description": "Fill row spacing, contour row spacing (0.25 to 20: past 1.5 the cloth shows between them), satin zigzag spacing, blanket prong spacing, or the distance between couching triangles." },
                    "length_mm": { "type": ["number", "null"], "description": "Max stitch length for fill and run." },
                    "pull_mm": { "type": ["number", "null"], "description": "Pull compensation per side." },
                    "width_mm": { "type": ["number", "null"], "description": "Satin width (strokes and borders), appliqué cover width, blanket prong length, or how wide couching triangles are." },
                    "split_mm": { "type": ["number", "null"], "description": "Satin auto-split: split stitches longer than this (0 = off; default 7)." },
                    "lean": { "type": ["number", "null"], "description": "Satin: how far the stitches lean from square across the column, degrees (−60 to 60; default 0). A few degrees keeps stitches from sinking between a knit's rows; more shows a slant." },
                    "even": { "type": ["boolean", "null"], "description": "Satin zigzag: true (the default) shares each step along the column between the stitch over and the stitch back, so both slant the same; false sews one straight across and the next the whole step." },
                    "rails": { "type": ["array", "null"], "items": { "type": "integer" }, "description": "Two-rail satin (a stroke path of two rails and any rungs): which two subpaths are the rails, counted from 1 in the path's order; the rest are rungs. Null: worked out from what crosses what (a rung crosses both rails), which can't tell a short column with exactly two rungs from its rungs." },
                    "border": { "type": ["boolean", "null"], "description": "Satin on a filled shape: true = along its outline, false = across it as a column. Couching on a filled shape: false = rows of yarn fill it, true or null = along its outline." },
                    "cut": { "type": ["boolean", "null"], "description": "Satin on a filled shape (a letter): true (the default) cuts it into columns where its strokes part, corners squared, one stroke running on and the other ending against it. False: read as strokes, each its own column, corners mitred, unless a corner is too sharp for a mitre to sew cleanly or a join can't be read clearly, when it's cut (or always mitred, with mitred true)." },
                    "mitred": { "type": ["boolean", "null"], "description": "Satin on a filled shape (a letter) with cut false: true mitres every corner however sharp. False: as cut says." },
                    "spiral": { "type": ["boolean", "null"], "description": "Contour fill wound as a spiral instead of rings, around what contour_follow says. Where a shape's rows part (an H's legs) each part has a spiral of its own." },
                    "underlay": { "type": ["boolean", "null"] },
                    "satin_underlay": { "description": "Satin underlay passes, or \"auto\".", "oneOf": [{ "type": "array", "items": { "type": "string", "enum": ["center", "contour", "zigzag"] } }, { "type": "string", "enum": ["auto"] }] },
                    "short_stitches": { "type": ["boolean", "null"] },
                    "repeats": { "type": ["integer", "null"], "description": "Running stitch passes over the line, 1 to 9: 1 is a single run, 2 a double run (out and back), 3 a triple run (bolder). An even number ends back where it started." },
                    "color": { "type": ["string", "null"], "description": "Thread color #rrggbb, or null for the SVG's color." },
                    "start": { "type": ["number", "null"], "description": "Where sewing starts: 0–1 along the object's outline (fills: the outer ring from its first point; lines: from their start). Null: the planner chooses." },
                    "end": { "type": ["number", "null"], "description": "Where sewing ends, 0–1 along the outline (the thread goes on from there to the next object)." },
                    "trim_before": { "type": ["boolean", "null"], "description": "Cut before this object if a thread is running, overriding route_mm. False allows automatic planning, overriding an inherited request if needed; null clears the explicit setting." },
                    "trim": { "type": ["boolean", "null"], "description": "Cut the thread after this object even if the next one is close. (To do the opposite, never cut after it, see join.)" },
                    "join": { "type": ["string", "null"], "enum": ["jump", "run", null], "description": "Never cut after this object: the thread goes on to the next object in the same color block however far it is. \"jump\": the needle is carried there, leaving a loose thread (tied at both ends) to snip by hand. \"run\": sewn straight there, which shows unless something sewn later covers it. Null: the planner decides. A trim or a stop on this object, or trim_before on the next, still cuts; setting it clears trim." },
                    "route_mm": { "type": ["array", "null"], "items": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 6 }, "maxItems": 40, "description": "Route the thread to this object by hand, from the object sewn before it in the same thread: the points [[x, y], …] (mm from the hoop center) it's sewn through with running stitches, instead of being cut (or going the planner's way). A point it curves through is [x, y, in_x, in_y, out_x, out_y]: its two handles, each from the point (as a person leaves it, reshaping the route with the path tools). Lay it where it won't be seen: along the edge of something in a like color, under what's sewn later, down a seam. A way that shows 2 mm or more is named in new_problems (and get_cuts gives shows_mm): redraw it or clear it. [] sews straight there. Null: the planner decides again. get_cuts says where the thread is cut and where each cut's ends are; set start (and the object before's end) to choose where the way begins and ends: it's joined straight to them, so keep them near its first and last points. A trim on the object before still cuts." },
                    "stop": { "type": ["boolean", "null"], "description": "Pause the machine after this object (to lay foam, or trim appliqué fabric)." },
                    "hidden": { "type": ["boolean", "null"], "description": "Hide the object: it isn't shown or sewn, and keeps its stitch settings for when it's shown again." },
                    "locked": { "type": ["boolean", "null"], "description": "Lock the object: the person can't select or move it on the canvas (a background, so dragging over it selects what's on top). It sews as usual, and these tools still change it." }
                }
            }
        })),
        json!({
            "name": "delete_object",
            "description": "Delete an object, or several (objects). A filled shape's outline (the object named \"<shape> (outline)\") goes with it; deleting the outline alone leaves the shape. Naming an outline that already went with its shape is fine: it's said so.",
            "inputSchema": { "type": "object", "properties": {
                "object": obj_schema(),
                "objects": { "description": "Several objects to delete at once, instead of object.", "oneOf": [{ "type": "integer" }, { "type": "string" }, { "type": "array", "items": { "oneOf": [{ "type": "integer" }, { "type": "string" }] } }] }
            } },
            "annotations": { "destructiveHint": true }
        }),
        json!({
            "name": "rename_object",
            "description": "Give an object a name (letters, digits and spaces). A filled shape and its outline share the name; its stitch settings stay.",
            "inputSchema": { "type": "object", "properties": { "object": obj_schema(), "name": { "type": "string" } }, "required": ["object", "name"] }
        }),
        json!({
            "name": "group_objects",
            "description": "Make one group of objects that are parts of one thing (the person then selects and moves them with one click, and Layers lists them together), or with `into` put objects into a group there already. They stay where they are and as they look, and are sewn together: a new group's objects where the last of them was, objects put `into` a group after the last of it (check the order with get_design where one must sew over another). A group needs a `name` that says what it is.",
            "inputSchema": { "type": "object", "properties": {
                "objects": { "description": "The objects: a list of names or indices, or \"all\".", "oneOf": [{ "type": "integer" }, { "type": "string" }, { "type": "array", "items": { "oneOf": [{ "type": "integer" }, { "type": "string" }] } }] },
                "name": { "type": "string", "description": "What the new group is (\"bridge\", \"left wing\"): letters, digits and spaces." },
                "into": { "type": "string", "description": "An existing group (its name, as get_design's `group` gives it) to put the objects into, instead of making one." }
            }, "required": ["objects"] }
        }),
        json!({
            "name": "ungroup_objects",
            "description": "Take objects out of the group each is in (\"all\": every object out of its group). They stay where they are, as they look and where they're sewn; a group left with nothing in it is gone.",
            "inputSchema": { "type": "object", "properties": {
                "objects": { "description": "One object, a list of them, or \"all\".", "oneOf": [{ "type": "integer" }, { "type": "string" }, { "type": "array", "items": { "oneOf": [{ "type": "integer" }, { "type": "string" }] } }] }
            }, "required": ["objects"] }
        }),
        json!({
            "name": "align_objects",
            "description": "Line objects up, or space them evenly, each moved as a whole (a shape with its outline). align: their left, right, top or bottom edges, or their centers (center: side to side; middle: up and down), to the box round them all, or to the hoop (to: \"hoop\"; center and middle together put something in the middle of the hoop). distribute: their centers evenly spaced between the first and the last (three or more). One undo step.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "objects": { "description": "One object (index or name), a list of them, or \"all\".", "oneOf": [{ "type": "integer" }, { "type": "string" }, { "type": "array", "items": { "oneOf": [{ "type": "integer" }, { "type": "string" }] } }] },
                    "align": { "type": "string", "enum": ["left", "center", "right", "top", "middle", "bottom"] },
                    "distribute": { "type": "string", "enum": ["horizontal", "vertical"] },
                    "to": { "type": "string", "enum": ["objects", "hoop"], "description": "What align lines them up with. Default objects." }
                },
                "required": ["objects"]
            }
        }),
        json!({
            "name": "combine_shapes",
            "description": "Illustrator's Pathfinder on filled shapes (in sewing order, back to front). Shape modes make one shape that replaces them: unite (all of them merged, so nothing is sewn twice where they overlap), minus_front (the one sewn first, less everything sewn after it: a hole or a notch), intersect (only where they all overlap), exclude (where an odd number overlap), minus_back (the one sewn last, less everything sewn before it); the result takes the front one's thread and stitch settings (minus_front: the back one's). Pathfinders keep each shape's thread and settings and place in the order: divide (a shape of every part they cut each other into; lines among the objects cut them too, and stay), trim (each shape loses what's hidden under shapes sewn after it, so nothing is sewn under anything), merge (trim, then touching shapes in the same thread and stitch type become one), crop (the others keep only what's inside the one sewn last, which goes), outline (a running stitch along every edge, edges shared sewn once; the shapes go). divide and outline take one shape or more; the rest two or more. Text is made outlines first.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "objects": { "description": "The shapes: a list of indexes or names, or \"all\".", "oneOf": [{ "type": "integer" }, { "type": "string" }, { "type": "array", "items": { "oneOf": [{ "type": "integer" }, { "type": "string" }] } }] },
                    "op": { "type": "string", "enum": ["unite", "minus_front", "intersect", "exclude", "minus_back", "divide", "trim", "merge", "crop", "outline"], "description": "Default unite." }
                },
                "required": ["objects"]
            }
        }),
        json!({
            "name": "move_object",
            "description": "Move an object in the sewing order. Later objects sew on top of earlier ones.",
            "inputSchema": { "type": "object", "properties": { "object": obj_schema(), "to": { "type": "integer", "description": "New 0-based position." } }, "required": ["object", "to"] }
        }),
        json!({
            "name": "transform_objects",
            "description": "Move, resize, rotate or mirror objects (together, around their combined center). Applied in order: size/scale, mirror, rotate, then move. Fill angles turn with the objects. Changes are written into the SVG as transforms.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "objects": { "description": "One object (index or name) or a list of them.", "oneOf": [{ "type": "integer" }, { "type": "string" }, { "type": "array", "items": { "oneOf": [{ "type": "integer" }, { "type": "string" }] } }] },
                    "width_mm": { "type": "number", "description": "Resize to this width (keeps proportions unless height_mm is also given)." },
                    "height_mm": { "type": "number", "description": "Resize to this height." },
                    "scale": { "type": "number", "description": "Scale factor, e.g. 1.5." },
                    "mirror": { "type": "string", "enum": ["horizontal", "vertical"] },
                    "rotate_deg": { "type": "number", "description": "Clockwise degrees." },
                    "move_to_mm": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2, "description": "Put the objects' center here [x, y] (mm from hoop center)." },
                    "move_by_mm": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2, "description": "Shift by [dx, dy] mm." }
                },
                "required": ["objects"]
            }
        }),
        json!({
            "name": "duplicate_objects",
            "description": "Copy objects with all their settings. The copies sew last (or just after or before the originals, with `order`) and are selected.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "objects": { "description": "One object (index or name) or a list of them.", "oneOf": [{ "type": "integer" }, { "type": "string" }, { "type": "array", "items": { "oneOf": [{ "type": "integer" }, { "type": "string" }] } }] },
                    "offset_mm": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2, "description": "Where the copies go relative to the originals. Default [3, 3]; [0, 0] with `order` front or back; [0, 0] alone is Paste in Place." },
                    "order": { "type": "string", "enum": ["last", "front", "back"], "description": "Where the copies are sewn. last (the default): after everything. front: just after the last of the originals (Paste in Front), so each copy lies on top of what it was copied from: an outline over a shape. back: just before the first of them (Paste in Back), under it: an appliqué's layers, a base under a detail. Front and back put the copies in the group the originals are in." }
                },
                "required": ["objects"]
            }
        }),
        json!({
            "name": "add_text",
            "description": "Add lettering in a system font: straight, or on an arc (positive arc_mm curves over the top like a badge's top text, negative along the bottom). The text stays editable with edit_text. Satin letters should be at least 5 mm tall.",
            "inputSchema": {
                "type": "object",
                "properties": text_props(true),
                "required": ["text"]
            }
        }),
        json!({
            "name": "edit_text",
            "description": "Change a lettering object's text or settings. It keeps its position, rotation and stitch settings.",
            "inputSchema": {
                "type": "object",
                "properties": text_props(false),
                "required": ["object"]
            }
        }),
        json!({
            "name": "list_fonts",
            "description": "Font families installed on this computer, for add_text.",
            "inputSchema": { "type": "object", "properties": { "search": { "type": "string" } } },
            "annotations": { "readOnlyHint": true }
        }),
        json!({
            "name": "open_file",
            "description": "Open a file in a new tab (or the empty tab in front), which becomes the document the other tools work on: an SVG, or a machine file (pes, pec, dst, exp, jef, vp3, zhs, cse) which opens as manual stitches you can move, scale and recolor. A file that's already open comes to the front instead, keeping its unsaved changes.",
            "inputSchema": { "type": "object", "properties": { "path": { "type": "string", "description": "Absolute path." } }, "required": ["path"] }
        }),
        json!({
            "name": "make_editable",
            "description": "Read the stitch file in front (a .pes, .dst, … as it opened: stitches only) back as shapes with stitch settings, in place of its stitches, one undo step. What it returns is compare_original's: every part beside the file's own stitches. Then go over it: see compare_original.",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "compare_original",
            "description": "While a design made editable from a stitch file is under review (from make_editable, or the person's Make Editable, until they press Done): how each part sews now beside the file's own stitches. With no arguments, every part, by number: its objects, what each is sewn as (satin, fill, run), the angle most stitches lie at, the median stitch length, how many satin columns; and how far apart the two are: different_pct (sewn in only one of them, or lying another way; under 20 is close), left_out_pct, turned_pct (of what both sew, lying more than 13 degrees another way), breaks_apart (places one breaks into satin columns and the other doesn't; 0 is right), added_cuts (times the thread is cut where the file sews on), bare_strips_mm (how long the gaps are between its columns). to_check marks the ones ZigZag wasn't sure of. text: a line of letters found: what it says, the font here most like it, alike_pct (how much of the letters' shapes is the same), its parts, and is_text_now: it's one editable text object, listed once by its first part, or still a shape a letter. With part or object, that one in full, with a picture of the original and one of it now, close up: for a satin, each column's spacing, where it starts and ends, and directions_mm, stitches across it that can be given to set_object's satin_directions_mm as they are. To make one match: set_part to read it another way; set_object for angle, spacing_mm, length_mm, satin_directions_mm, satin_breaks_mm, underlay and the rest; edit_path for its shape. Compare again after a change, and undo one that made it worse.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "part": { "type": "integer", "description": "One part, by its number." },
                    "object": { "description": "Or by one of its objects: index or name.", "oneOf": [{ "type": "integer" }, { "type": "string" }] },
                    "picture": { "type": "boolean", "description": "The two pictures: true with one part, false for all of them, unless set." }
                }
            },
            "annotations": { "readOnlyHint": true }
        }),
        json!({
            "name": "set_part",
            "description": "Read one part of a design under review (see compare_original) another way, in place of the objects it is now (their changes go), or mark it as looked over. Returns how it compares.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "part": { "type": "integer", "description": "Which part, by its number in compare_original." },
                    "object": { "description": "Or by one of its objects: index or name.", "oneOf": [{ "type": "integer" }, { "type": "string" }] },
                    "read_as": { "type": "string", "enum": ["zigzag", "satin", "columns", "fill", "original", "text", "shapes"], "description": "zigzag: as Make Editable read it. satin: its outline sewn in satin, laid along the file's stitches (the simplest satin to edit). columns: a satin for each column the file sews, drawn as its two edges and rungs, which keeps the file's directions and breaks. fill: its outline filled in rows. original: the file's stitches, exactly as sewn. text and shapes, for a part compare_original gives text with: all its letters as one line of editable text in the font found, or a shape each." },
                    "checked": { "type": "boolean", "description": "True: it's right, so the person needn't look it over (its mark turns green). False: it needs a look." }
                }
            }
        }),
        json!({
            "name": "list_documents",
            "description": "The documents open in the studio's tabs, in order: index, name, file, unsaved changes, and which one is in front (the one every other tool works on).",
            "inputSchema": { "type": "object", "properties": {} },
            "annotations": { "readOnlyHint": true }
        }),
        json!({
            "name": "switch_document",
            "description": "Bring another open document to the front, so the other tools work on it. By its index from list_documents, or its name.",
            "inputSchema": { "type": "object", "properties": {
                "index": { "type": "integer" },
                "name": { "type": "string" }
            } }
        }),
        json!({
            "name": "new_document",
            "description": "Open a new, empty document in a new tab and bring it to the front (the document you were on stays open in its tab).",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "group_colors",
            "description": "Reorder objects to cut thread changes, without moving anything above an object it should sit under.",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "set_document",
            "description": "Document-wide settings.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "fabric": { "type": "string", "enum": fabrics, "description": "Fabric preset; sets default densities and compensation." },
                    "machine": { "type": "string", "description": "The machine the design is for: an id or name from list_machines, or \"none\". The machine is the app's, not each document's: every open document and new one is set up for it, as when the user chooses one. Sets the hoop to the machine's default (a design already in one of its hoops stays there) unless hoop is given too, sets min_stitch_mm and lock to the machine's (the usual ones if it has none) unless given too, and makes the machine's file format the default for export." },
                    "min_stitch_mm": { "type": "number", "description": "No stitch shorter than this (0.1 to 1 mm; 0.3 is the usual), for machines that drop short stitches. Fill rows closer together than this are sewn in alternating passes and other short stitches merged, in the plan and in exported files. Choosing a machine sets it." },
                    "lock": { "type": ["object", "string"], "description": "The lock (tie-in and tie-off) stitches in exported files: style back (back and forth), triangle or none; each stitch's length (0.2 to 2 mm, never shorter than min_stitch_mm); how many (twos for back, threes for triangle). The usual is back, 0.4 mm, 4. A style alone may be given as text. Choosing a machine sets it.", "properties": { "style": { "type": "string", "enum": ["back", "triangle", "none"] }, "length_mm": { "type": "number" }, "count": { "type": "integer" } } },
                    "hoop": { "type": "string", "description": format!("The hoop's sewing field, width by height in mm. Standard hoops: {}. Any other size is a custom hoop, e.g. 150x220 (each side 10 to 1000 mm). One that isn't a rectangle has its shape after its size, as list_machines gives it, e.g. 130x130 round.", hoops.join(", ")) },
                    "remove_overlaps": { "type": "boolean", "description": "Skip fill hidden under later objects." },
                    "hat_order": { "type": "boolean", "description": "Sew center-out and bottom-up (for caps)." },
                    "group_colors": { "type": "boolean", "description": "Sew each thread in as few blocks as what's on top of what allows (default true). False: objects are sewn exactly as listed, one thread change wherever the thread differs." },
                    "over_sewn": { "type": "boolean", "description": "Where the thread can't get from one part of an object to the next out of sight (under stitches still to come, or under what's sewn later), sew it over the fill already sewn instead of cutting it: fewer trims, but the running stitch lies on top of the fill. Default false: cut." },
                    "connect_mm": { "type": "number", "description": "Sew across gaps up to this long (mm), between objects or the separate parts of one, with running stitches instead of cutting the thread, where there is no way round out of sight (under a fill or what is sewn on top: that travel is made anyway); 0 cuts those." },
                    "blend_mm": { "type": "number", "description": "Sew across gaps up to this long (0 to 15 mm; 0 is off) where the thread is close in color to what it would lie on, instead of cutting it: the same thread, a lighter or darker one, or bare cloth of its own color (preview_color is the cloth, so set that right first). The plainer it would show, the less far it goes: all of blend_mm on a matching thread, a bit over half for light red on red or navy on royal blue, nothing for white on black, never less than connect_mm. Saves trims where a line of thread won't be seen; get_design's stats say how many (blended_gaps)." },
                    "preview_fabric": { "type": "string", "enum": std::iter::once("none").chain(zigzag::cloth::Cloth::ALL.iter().map(|c| c.name())).collect::<Vec<_>>(), "description": "The fabric the canvas shows under the design, in preview_color (none: just the color). Only how it looks on screen: `fabric` is what sets the stitches." },
                    "preview_color": { "type": "string", "description": "Fabric color for previews, #rrggbb (e.g. the hat's color). With blend_mm, also what a thread crossing bare cloth is judged against." }
                }
            }
        }),
        json!({
            "name": "list_machines",
            "description": "The machines a document can be set up for (set_document's machine): ZigZag's and the user's own. Each has its hoops (width by height in mm), the hoop a new design starts in, the file format it reads if known, the shortest stitch and locks it asks for if any, its link if ZigZag sends designs straight to it (skitch: Bluetooth, brother-wlan: Wi-Fi and cable, brother-wifi: Wi-Fi, both with send_to_machine; the rest take an exported file), whether it has been sewn on from ZigZag, whether it's one of the user's machines (yours: added from ZigZag's or made_by_you), and whether the user made or changed it. Also the document's machine and the one new documents start with.",
            "inputSchema": { "type": "object", "properties": {} },
            "annotations": { "readOnlyHint": true }
        }),
        json!({
            "name": "gui_guide",
            "description": "How the person does something by hand in ZigZag's window: which tool, menu command, panel row or key. Call it when they ask how to do something themselves, where a setting is, or what a tool is for, and to say where a change you made can be found by hand; don't guess at the window from these tools' names. With no arguments: the window's layout, every tool in the tool strip with its key, the menus, the panels and the stitch types. `find` gives everything that matches a word or two (\"rung\", \"fill angle\", \"trim\"): a tool's steps, a menu command's path and key, the panel row a set_object setting is in, and what each of these tools is by hand. `topic` gives one part in full; its `screen` is the window as it is now: every control in sight by its exact name, with its kind, where it is (the tool strip, a panel, what's open in front), which choice is the one chosen and what's greyed (with `find`, those with that in their name). The workflows topic has examples for combining tools, including guided satin, lettering, routing and Pathfinder. Local menus report enabled and checked states for the current selection. Read screen before writing a lesson's steps, with what the lesson works on selected, so no name is a guess. Keys and names are those of the system and language the person's window is in.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "find": { "type": "string", "description": "A word or two to look for, in any case; every word has to be in an entry. With `topic`, only in that part." },
                    "topic": { "type": "string", "enum": ["tools", "menus", "panels", "stitch_types", "settings", "by_hand", "windows", "workflows", "screen"], "description": "One part in full: workflows (multi-tool examples and checks), screen (what's on screen in the window now, by name: see above), tools (each with its steps), menus (every command with its key), panels, stitch_types, settings (each set_object setting by hand), by_hand (each of these tools by hand), windows (what each of the app's own windows and dialogs holds, by its controls' names, and how it's closed: Settings with its machines and Min stitch, Issues, Simplify Design, Trace Image, the Edit Stitches mode, zooming the view)." }
                }
            }
        }),
        json!({
            "name": "teach",
            "description": "Show the person how to do something by hand: a lesson carried out in the window by a teacher's pointer (blue), which glides to each tool, menu command, panel control or spot on the canvas, outlines it and really uses it, as the person watches, or takes it a step at a time (a bar over the canvas: play, pause, next step, back a step). Steps edit the active design by default. For practice set practice true on the first call to open Split on a copy. Use point for explanations. For workflows adapt the steps array only, replacing example coordinates and names. First work the steps out: gui_guide for which tool, command and panel row, its screen topic for the exact names of what's on screen now (a control is clicked by the name it has there: \"Thread color\", not a description of it), get_design for the objects. Each step has `say` (one short sentence shown in the bar: what's done, and why) and `do`, its actions in order, each one of: {\"tool\": \"Fill Angle\"} takes a tool in the tool strip (one behind another in its slot is taken from the slot's flyout; a shape is taken by its own name, \"Ellipse\", \"Rectangle\", \"Polygon\", \"Star\" or \"Line\", which are the Shapes tool's); {\"menu\": \"Object › Path › Add Outline\"} opens the menus to a command and chooses it (a path that ends at a menu or a submenu, \"Object › Path\", opens that and leaves it open, to point at what's in it; a command that asks for a file, File › Open…, File › Import… or File › Import Reference Image…, takes it as \"file\": \"/full/path.png\", since the dialog it opens is the system's, where the teacher's pointer and keys don't go: without `file` the dialog opens and the lesson waits for the person to choose in it); {\"panel\": \"Stitch\"} shows a panel, opening, unfolding or bringing it to the front of its tabs as a person would, and points at it; {\"click\": place} clicks (\"double\": true, \"right\": true, \"shift\" / \"alt\" / \"cmd\": true); {\"drag\": {\"from\": place, \"to\": place}} drags (\"via\": [place, …] passes through those, in order, the button held: a drag along a curve, as a Knife cut or a brush stroke is drawn); {\"type\": \"3.5\"} types into the field just clicked, in place of what it held, and enters it (with Enter; in a dialog or a window, where Enter would be its main button and close it, with Tab, so it stays open for the lesson: its OK or Done is clicked when the lesson gets there; \"enter\": false leaves the entering out); {\"key\": \"Escape\"} presses a key (with its modifiers, \"Shift+Tab\"; a command's own keys, \"Cmd+D\", run the command); {\"point\": place} only points at it (and shows what appears only under the pointer: the pencil beside a part of Settings); {\"zoom\": {\"object\": \"leaf\"}} or {\"zoom\": {\"mm\": [x, y], \"across_mm\": 10}} draws the view in on an object or a spot, the pointer over it, as a pinch or the wheel does (or out, when that's wider than the view): do it before working on points too close together to tell apart, and {\"menu\": \"View › Zoom to Fit\"} after. Any action may carry a `tip`, a note shown beside the control while it's used: what it is, or why this value, in a sentence or two. A place is a control's name as the window shows it, alone (\"Satin\") or as {\"label\": \"Angle\", \"panel\": \"Stitch\", \"kind\": \"field\"} (`panel` says where to look; `kind`, when one name is two controls: button, drop-down, field (a box a number or text is typed in), slider, checkbox, menu item, tab, row, text); or on the canvas {\"object\": \"leaf\"} (where a click takes that object; \"at\": [0.5, 0.1] for a spot across its box. As by hand, a click on an object in a group takes the whole group, and \"cmd\": true beside the click, {\"click\": {\"object\": \"leaf\"}, \"cmd\": true}, the one object; one too small to click as the view is, the teacher zooms in on first, and puts the view back when the lesson is over; one under others is clicked by its Layers row instead) or {\"mm\": [x, y]}, any spot of the design in view (the points get_path and get_stitches give are such spots: a point is clicked or dragged there with the tool that edits it; with View › Smart Guides on, what's dragged snaps to the points and lines near it, as by hand, so turn it off first where the exact spot matters); or {\"layer\": \"leaf\"}, the object's row in the Layers panel (in the Sequence panel when that's the one in front; the list is scrolled to the row, and a group or color block it's under is opened); or {\"connection\": \"leaf\"}, the green line the thread is sewn to that object by (with Select: a click takes hold of it, then a drag from it pulls a point out of it to bend it). Where the thread is cut before an object there is no connection, and the step says so; an object a step names that the design doesn't have is answered as an error before any of the lesson is shown (as far as the lesson hasn't yet drawn or made objects of its own: after that a name is found when its step comes), so give the names as get_design has them; and the lesson is rehearsed out of sight before it's shown, by a ZigZag with no window, on a copy of the design with the panels as they are: if a step can't be shown there, the answer is an error that says which step and what was on screen, nothing has been shown to the person, and the lesson is given again whole, put right (a rehearsal takes a few seconds; it goes as far as the lesson's first command on files or documents, the Agent panel or a system dialog, and what comes after is found in the window); never aim at a connection by its mm, where a drag with Select moves whatever object lies under the pointer. To set a number, click its field and then type; to choose from a drop-down, click it and then click the choice. A setting's row is only there while an object it applies to is selected: select first. For guided satin, select one satin fill in Column mode and use Fill Angle with Stitch Direction or Virtual Divisions. Read gui_guide workflows for examples. Stitch settings are set one object at a time: with several objects selected, the Stitch panel has their settings only when all of them share a stitch type (a value typed then sets them all); with different types it shows a Multiple tile and no settings at all. get_design's `selected` and gui_guide's screen say what is selected now (often everything, after a Select All), so a lesson that changes a setting starts by selecting the one object, alone (a plain click on it, or on its layer's row, takes it alone, whatever was selected), says in that step's `say` that it's selected alone, and gives several objects a step each unless they share a type. A control in a panel that's closed, folded or behind another's tab needs no step of its own: the teacher opens the panel on its way, in sight, and presses the panel's More for a row that's put away under it. A stitch type's tile in the Stitch panel is clicked to change the type: the one the object already has (a new closed shape is a Fill) is left alone, since a second click on it turns the object's stitching off and its settings go from the panel (the teacher leaves that press out and says so; Stitch › Stitch Type sets a type whatever it was). A thread in the picker goes by its name and number (\"Red (800)\", \"Dark Brown (058)\"): its name alone does where only one thread has it, and gui_guide's screen lists the picker's threads by name. What's just been drawn stays selected, so its stitch type, settings and thread can be set at once, with no click on it; and with a path selected, a Pen or Curvature click on its outline or on one of its points edits that path (adds a point, takes one out) and draws nothing new: before drawing the next shape let go of the selection, {\"menu\": \"Edit › Deselect All\"}. New objects are named as get_design then has them, numbered on from the highest number the design has (a picture imported takes one: on an empty design, the first shape drawn after File › Import Reference Image… is drawing 2, not drawing 1; a draft's answer names every object it made, so name them as it does): drawing 1, drawing 2…, a copy \"drawing 1 (2)\", an outline \"drawing 1 (outline)\"; words typed with the Type tool are \"text Text\" whatever they say (get_design has what they say under lettering). Words go onto the canvas with {\"tool\": \"Type\"}, a click where they start, {\"type\": \"SUNNY\", \"enter\": false} (Return there would start a new line) and {\"key\": \"Escape\"} to finish: the text stays selected, and its Lettering panel (Height, Font) is there from then. The thread picker stays open after a thread is clicked in it: {\"key\": \"Escape\"} closes it where the next step needs what's under it. A shown lesson's answer says the steps were carried out, not that each value took: read the result back with get_design. A size or a position (the Transform panel, Lettering's Height) is typed in the window's unit, which may be inches (gui_guide's screen says): write the unit with the number, {\"type\": \"9 mm\"}; stitch settings are in mm and take a bare number. A drag takes the same modifiers as a click, beside it (\"alt\": true). A step holds 30 actions at most: one thing done, in a few actions, is a step a person can follow. A lesson in how to design, draw or make something shows it made with the app's own tools, as a person would build it up (shapes, Pen or Curvature, the brushes, Shape Builder, Type, then the Stitch panel): not a picture traced in its place; for a complete picture use reference_shapes then reference_drawing with draft true (it supplies the reference import and all drawing actions); unless a picture is what they asked about (how to import, place or trace an image), when the lesson shows that and may use one you generate. Keep a lesson to what was asked, and give all of it as one lesson where you can (its bar says the lesson is whole only once you've stopped working). The teacher waits while the app works (an image being traced). What's under a window, a dialog or a list that's open (Issues, over the panels) can't be pressed until that's closed, and the step says so rather than press through it: close it in a step first (its own button, or Escape, which also lets go of the selection). gui_guide's windows topic says what each of the app's windows and dialogs holds before it's opened. The answer comes when it has played through (a lesson longer than about a minute and a half is answered while it's still playing, and says so; one whose window is covered, minimised or hidden waits for the person to look at it, and the answer says that), and names what the lesson left open (a window, a dialog, a list, the Edit Stitches mode) with what's in it, to teach on from; or it says which step couldn't be shown and what is on screen there, the steps before it done, so that step can be put right and the rest taught in another call (what the failed step had opened, a menu or the thread picker, may still be open, and the answer names it: the next lesson starts with it open, where a click on what opened it would close it); or that the person has taken to stepping through it themselves. A lesson plays through by itself, one step after another; paused from its bar, it waits after the step it's showing for the person to go on (Next, or Play), and the answer says they're taking it a step at a time. With Split on (the lesson's bar) the lesson is given on a copy beside the person's design, which stays theirs to try each step on: the answer says so, and their design is then not changed by the lesson. A lesson stays with the document it was given in: if the person goes to another it waits there, paused, and the answer says so. The person can save a lesson as a video themselves (Video… on its bar, once it has played, in the window's shape or square, portrait or vertical for a phone): it's theirs to press, there's no tool for it. The video has each step's `say` in large words over the picture and is played fast enough to fit a minute, so a lesson someone means to share is better for short sentences and few steps. If the person presses End on the lesson's bar the lesson is over and they're back at what they were doing: the answer says so, and teach is refused from then until they ask for something again. {\"stop\": true} closes a lesson. Don't keep the person waiting for a long lesson to be written: nothing is on screen until the first call. For a lesson of more than three or four steps, call teach with the first two or three as soon as they're worked out, with `more` true: they start at once, the call answers straight away, and the person watches them while the next steps are written. Then call teach again with only the steps that follow (`more` true again while there are more to come, and left out with the last ones): they join the lesson where the others end, counted on as one lesson. Each part is rehearsed out of sight first, behind the steps before it; if a step in it can't be shown, the steps before that one are shown anyway and the answer says which step to put right and give again, with the ones after it. A step that fails in the window after a `more` call was answered is told to the next call. An answer to steps that drew, moved or resized something carries a picture of the drawing as they leave it: look at it, and put right in the steps that follow whatever isn't where it belongs. A lesson that draws something out of several shapes (a truck, a cup, a logo: parts that must sit right against each other) is drafted first, not started at once: call teach with `draft` true and every step. It's carried out out of sight, nothing is shown, and the answer is the picture; if a part is wrong, correct the steps and draft once more, then {\"show_draft\": true} starts the lesson at once, as drafted. Only a drawing is drafted. The person has nothing on screen meanwhile: write a draft's steps without delay.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "title": { "type": "string", "description": "What the lesson is, in a few words: \"A satin border round the leaf\"." },
                    "reference_drawing": {
                        "type": "object",
                        "description": "For a complete picture use the plan returned by reference_shapes. ZigZag supplies ordinary drawing steps for every part, starting with the reference import, and checks each. The whole picture is tried out of sight before any of it is shown. Give it in parts, so the person isn't kept waiting for every caption: captions for the import and the first two or three parts, without draft, then the next few while those are drawn (the answer says which come next). Only put extra steps after the drawing in steps, with the last captions.",
                        "properties": {
                            "id": { "type": "string", "description": "The reference_drawing id from the latest reference_shapes call in this tab." },
                            "captions": { "type": "array", "items": { "type": "string" }, "description": "The first call: one sentence about importing the reference, then one for each of the first entries of reference_drawing.parts, in that order. Later calls: one for each of the entries that come next. Explain the part and the listed tool." },
                            "from_part": { "type": "integer", "description": "Only after drawing a part yourself in its place: the `n` of the entry these captions start at." }
                        },
                        "required": ["id", "captions"]
                    },
                    "practice": { "type": "boolean", "description": "Use Split from the first step on a copy beside the learner's design. Set on the first call or draft for practice, demonstrations without edits, or when asked to preserve the original. File and application commands still act on the real window. Do not use those to demonstrate on a copy." },
                    "video_title": { "type": "string", "description": "What a video of the lesson opens on, alone on screen in large words: one short line, eight words at most, that tells someone who hasn't asked anything what they're about to learn. \"Learn how to make a Santa ornament\", \"How to turn a fill into a satin border\". Given with the lesson's first steps." },
                    "steps": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "say": { "type": "string", "description": "One short sentence, shown while the step is done." },
                                "do": { "type": "array", "items": { "type": "object" }, "description": "The step's actions, in order (see above)." },
                                "fixes": { "type": "object", "description": "Only on a step that puts right something an earlier step of this lesson did wrong (a part drawn in the wrong place): `step`, that earlier step's number, and `do`, its actions as they should have been (`say` too, to change its sentence). The lesson in the window is shown as given; a video of it shows the earlier step done right and leaves this one out.", "properties": { "step": { "type": "integer" }, "do": { "type": "array", "items": { "type": "object" } }, "say": { "type": "string" } }, "required": ["step", "do"] }
                            },
                            "required": ["say"]
                        }
                    },
                    "more": { "type": "boolean", "description": "More steps follow in another call: these start now and the call answers at once, so the rest is written while they're shown. Leave it out with the last steps." },
                    "draft": { "type": "boolean", "description": "Carry the whole lesson out out of sight, on a copy of the design, and show the person nothing yet: the answer is a picture of what the steps leave on the canvas, to look at and correct. For a lesson that draws something. Give every step, without `more`." },
                    "show_draft": { "type": "boolean", "description": "Show the lesson last drafted, as it was drafted: nothing else is given with it." },
                    "from": { "type": "integer", "description": "Change the lesson that's open from this step (its number, from 1): the design goes back to how it was before that step, and these steps replace it and the ones after it. It stays the same lesson. For when the person asks, during a lesson, for a step done another way. One more than the lesson's last step adds steps after it." },
                    "stop": { "type": "boolean", "description": "Close the lesson that's open." }
                }
            }
        }),
        json!({
            "name": "render_preview",
            "description": "Render the stitches as they'll be sewn (PNG), on the preview fabric color with the hoop outline. With artwork true, render the drawing itself (the shapes as drawn, in their thread colors) instead, to tell a crude drawing from detail the stitching loses. Zoom in with region or object to check small details closely.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "width_px": { "type": "integer", "description": "Image width, 200–2000. Default 900." },
                    "show_jumps": { "type": "boolean", "description": "Draw jump stitches. Default true." },
                    "thread_mm": { "type": "number", "minimum": PREVIEW_THREAD_MIN_MM, "maximum": PREVIEW_THREAD_MAX_MM,
                        "description": "Override thread width in mm for this stitch preview only. Defaults to the Studio preference (initially 0.40 mm). Does not change the design or artwork view." },
                    "fit": { "type": "string", "enum": ["design", "hoop"], "description": "Frame the design closely or show the whole hoop. Default design." },
                    "artwork": { "type": "boolean", "description": "Draw the artwork as drawn instead of the stitches. Default false." },
                    "region": {
                        "type": "object",
                        "description": "Close-up: frame just this area (mm from the hoop center, like object positions).",
                        "properties": {
                            "x_mm": { "type": "number", "description": "Center x." },
                            "y_mm": { "type": "number", "description": "Center y." },
                            "width_mm": { "type": "number" },
                            "height_mm": { "type": "number" }
                        },
                        "required": ["x_mm", "y_mm", "width_mm", "height_mm"]
                    },
                    "object": { "description": "Close-up on one object (with a little room around it), named as in other tools.", "oneOf": [{ "type": "integer" }, { "type": "string" }] }
                }
            },
            "annotations": { "readOnlyHint": true }
        }),
        json!({
            "name": "get_annotations",
            "description": "The notes the person pinned on the canvas, still to be dealt with: each one's number, what it says, where (a point, or a box, in mm from the hoop center), the objects it's on, and whether it's new or was sent with an earlier request.",
            "inputSchema": { "type": "object", "properties": {} },
            "annotations": { "readOnlyHint": true }
        }),
        json!({
            "name": "resolve_note",
            "description": "Mark one of the person's canvas notes done (it leaves the canvas), with a few words on what you did about it.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "number": { "type": "integer", "description": "The note's number (get_annotations)." },
                    "reply": { "type": "string", "description": "What you did, in a few words." }
                },
                "required": ["number"]
            }
        }),
        json!({
            "name": "start_variants",
            "description": "Start making versions for the person to compare: the design as it is now becomes the original they're shown beside. Then make each version and call save_variant.",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "save_variant",
            "description": "Keep the design as it is now as a version (the person sees it beside the original and the others, and chooses), and put the original back to start the next version from.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "label": { "type": "string", "description": "How this version differs, in a few words (\"Bolder satin border\")." }
                },
                "required": ["label"]
            }
        }),
        json!({
            "name": "show_comparison",
            "description": "Show the person the latest versions side by side with the original (or, if there are none, the design before and after the last request), filling the canvas; or put that away (show: false) so the canvas shows the design again. start_variants shows it by itself.",
            "inputSchema": {
                "type": "object",
                "properties": { "show": { "type": "boolean", "description": "Default true." } }
            }
        }),
        json!({
            "name": "review_design",
            "description": "Review the whole design as an embroiderer would before it's sewn, and say what to fix: the sewing basics first (objects with no underlay where they need it, rows too far apart to cover the cloth, fills running the same way as what they sit on or touch, thread sewn across finished fill, satin underlay that doesn't suit its width, shapes sewn only as an empty outline, a patch border not sewn last or too narrow, lettering too small to read, lines sewn across a plain ground, specks the trace left sewn as loops), then what it costs to sew (threads, thread changes, trims and the objects behind most of them, threads sewn in more than one block, time), what may not read clearly (pieces under 1.5 mm, gaps sewn across in plain view, threads too close to the fabric's color, touching objects in threads too alike to tell apart), stitch types that may suit a shape better (a narrow band filled that satin would sew cleaner, a satin too wide) and fill angles for flow (rows along a piece's length) and dimension (touching pieces set apart), and the problems check_design finds. What document settings would save trims (what_ifs) is tried on copies. With a picture of the stitches at about their real size on a screen, to judge whether it reads. Use it after generating or changing artwork, and fix what costs or reads badly without taking out shading, highlights or features.",
            "inputSchema": { "type": "object", "properties": {} },
            "annotations": { "readOnlyHint": true }
        }),
        json!({
            "name": "ask_teach_or_do",
            "description": "Ask the person whether they'd like to be shown how to do what they asked for by hand, or to have it done: a card in the chat with two buttons, Teach me and Do it. Only when there's a reasonable chance they want to learn it: they ask how something is done, why something is as it is, or how they'd put it right (\"how do I make this line straight?\", \"why can't this be satin?\", \"how do I fix these issues?\"). Not when they simply want the result (\"make this line straight\", \"clean up the trims\", \"add a border\": do it, without asking); not when they ask to be taught or shown (\"teach me\", \"show me how\": go straight to teach); not while teaching mode is on; not for a question that words alone answer; and not twice for one request. Call it before doing or showing anything, then end your reply in a line at most: their answer comes as their next message, Teach me (show it with teach) or Do it (make the change with the tools).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "task": { "type": "string", "description": "What they asked for, in a few words they'd recognise, as a title: \"Straighten this line\"." }
                },
                "required": ["task"]
            }
        }),
        json!({
            "name": "offer_choices",
            "description": "Only when there are really different ways to go, or a trade-off that's the person's to weigh (not for a change that's clearly better, not by habit, and not more than one in a reply): ask them to pick one of a few changes, as a card in the chat: your question, then each option with what it gains and what it costs (how it changes the look), and the exact steps that make it. They click the one they want and the studio makes it at once (one undo step); you don't make it yourself. An option to do them all (when they go together) and a last one, keeping it as it is, are added for them (don't add those); a single choice shows as your question with a button for it and one for Not now. An optional change is offered this way, never only mentioned in your summary. Write for a beginner: each label in everyday words, and each detail saying what they'd see on the fabric and what it means for sewing, with no setting names or embroidery jargon left unexplained. Use it for changes that are theirs to decide: a document setting whose thread shows (review_design's what_ifs), a stitch type or fill angle you're unsure reads better, a bigger change to the look. Steps are tool calls as in a batch ({tool, arguments}); they can't open, save, export or switch documents, undo, or offer more choices.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "title": { "type": "string", "description": "What the choices are about, short and clear: \"Fewer trims\"." },
                    "question": { "type": "string", "description": "What you ask the person, one sentence in plain words: \"Which of these should I do?\"" },
                    "combine": { "type": "boolean", "description": "Whether the changes can be made together, as an option to do them all (added when they don't set the same thing differently). Default true." },
                    "choices": {
                        "type": "array",
                        "minItems": 1,
                        "maxItems": 4,
                        "items": {
                            "type": "object",
                            "properties": {
                                "label": { "type": "string", "description": "The change in a few words (one line), in everyday words a beginner knows: \"Let the thread run over the trunk\", not a setting's name." },
                                "detail": { "type": "string", "description": "One short sentence (about 90 characters; it's cut at two lines): what it does, in plain words: what they'd see on the fabric, and what it means for sewing. E.g. \"The machine stops to cut the thread 27 times instead of 89, so it sews faster, but a few short lines of thread will show on the trunk.\" No jargon (trims, travel, fill, satin) without saying what it means." },
                                "steps": { "type": "array", "minItems": 1, "items": { "type": "object", "properties": { "tool": { "type": "string" }, "arguments": { "type": "object" } }, "required": ["tool"] } }
                            },
                            "required": ["label", "steps"]
                        }
                    }
                },
                "required": ["title", "question", "choices"]
            }
        }),
        json!({
            "name": "check_design",
            "description": "List every design issue, including stitch quality and hoop fit. Where measured, at_mm gives [x, y] from the hoop center, y down.",
            "inputSchema": { "type": "object", "properties": {} },
            "annotations": { "readOnlyHint": true }
        }),
        json!({
            "name": "get_cuts",
            "description": "Where the thread is cut as the design stands, in sewing order: for each cut, the object it's cut after and the one it starts again on (same thread), where the thread leaves and where it begins again (mm from the hoop center), and how far apart those are. To save one by hand, give the object it begins on a route_mm (set_object): a way for the thread to be sewn there out of sight. Also the ways already routed by hand and the gaps blended across (set_document's blend_mm).",
            "inputSchema": { "type": "object", "properties": {} },
            "annotations": { "readOnlyHint": true }
        }),
        json!({
            "name": "get_svg",
            "description": "The embroidery document as SVG, with every object's stitch settings written into its id. Local reference images are omitted.",
            "inputSchema": { "type": "object", "properties": {} },
            "annotations": { "readOnlyHint": true }
        }),
        json!({
            "name": "select",
            "description": "Select an object in the editor so the person sees it highlighted (null to clear).",
            "inputSchema": { "type": "object", "properties": { "object": { "oneOf": [{ "type": "integer" }, { "type": "string" }, { "type": "null" }] } } }
        }),
        json!({
            "name": "undo",
            "description": "Undo the last change (yours or the person's).",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "redo",
            "description": "Redo the change last undone.",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "save",
            "description": "Save the document as SVG (settings stored in object ids). Without a path, saves over the open file.",
            "inputSchema": { "type": "object", "properties": { "path": { "type": "string", "description": "Absolute path ending in .svg, or a file name alone (Rose.svg) for the person's exports folder (see export)." } } }
        }),
        json!({
            "name": "export",
            "description": "Write a machine file: pes (Brother, Baby Lock), dst (Tajima, most commercial machines), exp (Melco, Bernina), jef (Janome), vp3 (Husqvarna Viking, Pfaff), pec, or pen (raw Skitch stream). Or html: a printable production worksheet (picture, size, time, and each color stop with a picture of what it sews, its thread in the chosen chart, stitches, trims and time; a client proof page can be ticked on in the page). Or template: a printable PDF at actual size to place the hoop by: the stitches in their thread colors (or a grey silhouette, colors false), a line around them (contour or rectangle, margin_mm 0–10, default 2) and a cross at the hoop's center to line up with the hoop's marks; outline, margin_mm, paper (a4, letter) and colors apply to it, and its path ends in .pdf. Or all: every machine file at once (pes, dst, exp with its .inf, jef, vp3, pec), named after the design, with a README.txt saying which machines read which, the worksheet and a preview PNG, into the folder the path names (made if it isn't there) or into a zip if the path ends in .zip (what a seller of embroidery files puts in a listing). Without a format, the one the path ends in (.dst). The path always ends in its format, but for all (a folder or .zip) and template (.pdf).",
            "inputSchema": { "type": "object", "properties": { "format": { "type": "string", "enum": ["pes", "dst", "exp", "jef", "vp3", "pec", "pen", "html", "template", "all"] }, "outline": { "type": "string", "enum": ["contour", "rectangle"], "description": "For template: the line follows the stitches (contour, default) or boxes them (rectangle)." }, "margin_mm": { "type": "number", "description": "For template: space between the stitches and the line, 0–10 mm. Default 2." }, "paper": { "type": "string", "enum": ["a4", "letter"], "description": "For template: the paper size. Default a4." }, "colors": { "type": "boolean", "description": "For template: the stitches in their thread colors (default true), or a grey silhouette for a black-and-white printer (false)." }, "path": { "type": "string", "description": "Absolute output path; or, when the person hasn't said where, a file name alone (Rose.pes, or Rose or Rose.zip for all), which goes in the exports folder they chose in Settings (Documents/ZigZag unless they chose another); the answer gives the whole path." }, "extras": { "type": "boolean", "description": "For all: also the worksheet and preview PNG. Default true." }, "objects": { "type": "boolean", "description": "Also write PATH.objects.json beside a machine file: which object each stitch, jump and trim in it is for (the objects, and the runs of commands for each, numbered as the file has them), so a checker can name the shape behind a stitch. Not for pen, html or template. Default false." } }, "required": ["path"] }
        }),
        json!({
            "name": "export_names",
            "description": "Personalised copies, as for an Etsy order with a name on each (File › Export › Export Names…): set each name in turn in a text object of the design (its font, height and settings; centered across where the text is) and write one machine file per name into a folder, named after the name with only letters, numbers, - and _ (Brother machines don't list other names; Zoë → Zoe.pes, a name that comes twice once; one in another script gets a code of its own, 李 → name_3f9a2c.pes, so say whose file is whose). A file of that name already in the folder is replaced, and its row says replaced (replaces, in a dry_run given the folder). Each name is checked: the design wider or taller than the hoop, letters under 5 mm tall, characters the font hasn't got; these are warnings, and the file is written anyway. Give the names as a list, or as text (a name a line, or a CSV with a header: a personalisation column, Etsy's Variations with Personalization:…, or a Name column), or as the path of such a file. dry_run sets and checks every name without writing anything. The open design isn't changed.",
            "inputSchema": { "type": "object", "properties": {
                "names": { "type": "array", "items": { "type": "string" }, "description": "The names, one per file (a line break makes a name of two lines)." },
                "text": { "type": "string", "description": "The names as text: one a line, or a CSV export." },
                "csv_path": { "type": "string", "description": "Absolute path of a CSV or text file of names (an Etsy orders export works)." },
                "folder": { "type": "string", "description": "Absolute path of the folder the files go in (made if it isn't there), or a folder name alone, made in the person's exports folder (see export). Required unless dry_run." },
                "format": { "type": "string", "enum": ["pes", "dst", "exp", "jef", "vp3", "pec"], "description": "Default: the one the document's machine reads, else pes." },
                "object": { "oneOf": [{ "type": "integer" }, { "type": "string" }], "description": "The text object the names go in (name or index), when the design has more than one. Default: the selected one, else the first." },
                "worksheet": { "type": "boolean", "description": "Also write a production worksheet (NAME.html) beside each file. Default false." },
                "dry_run": { "type": "boolean", "description": "Only set and check each name: sizes and warnings, nothing written. Default false." }
            } }
        }),
        json!({
            "name": "export_sizes",
            "description": "The design at several hoops' sizes, as a seller of embroidery files lists it (File › Export › Export Sizes…): for each hoop, the design scaled up or down to fill it (less 2 mm all round) and its stitches worked out again at that size, not stretched. All in one .zip, with a README listing each size and its file, named after the design and the hoop (Rose_130x180.pes). Each size comes back with its scale, what it measures and its warnings: letters under 5 mm tall, and objects that keep stitches of their own (from a machine file, or edited by hand), which are stretched. dry_run answers that alone, without writing anything. The open design isn't changed.",
            "inputSchema": { "type": "object", "properties": {
                "hoops": { "type": "array", "items": { "type": "string" }, "description": "Sewing fields, WIDTHxHEIGHT in mm (\"130x180\"). Default: 100x100, 130x180, 160x260 and 200x200." },
                "path": { "type": "string", "description": "Absolute path of the .zip, or a file name alone (Rose.zip), which goes in the person's exports folder (see export). Required unless dry_run." },
                "format": { "type": "string", "enum": ["pes", "dst", "exp", "jef", "vp3", "pec", "all"], "description": "Or all: every machine format, each size in a folder of its own. Default: the one the document's machine reads, else pes." },
                "worksheet": { "type": "boolean", "description": "Also a production worksheet (HTML) for each size. Default false." },
                "dry_run": { "type": "boolean", "description": "Only say what each size will be. Default false." }
            } }
        }),
        json!({
            "name": "place_file",
            "description": format!(
                "Place a file in the open design (File › Import…, Illustrator's Place). A machine file ({}) comes in as manual-stitch objects at the size it was digitized (scaling would change its stitch lengths), one per run, in one group named after the file, on top of what's there (sewn last). Move it with transform_objects. An SVG is placed as add_svg places it, and an image is traced with default settings (trace_image has the options).",
                zigzag::formats::READABLE_FORMATS.join(", ")
            ),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Absolute path of the file." },
                    "x_mm": { "type": "number", "description": "Center of what's placed, mm right of the hoop center. Default 0." },
                    "y_mm": { "type": "number", "description": "Center of what's placed, mm below the hoop center. Default 0." }
                },
                "required": ["path"]
            }
        }),
        crate::teach::picture::spec(),
        json!({
            "name": "reference_shapes",
            "description": "What's in a picture, as the shapes a lesson draws over it by hand: for teaching how to draw something pictorial (an animal, a person, a scene) from a picture rather than from coordinates alone. It traces the picture out of sight and changes nothing. Its shapes come back to front, the largest first kept, each with its thread (by the name the picker has it), its box and either a tool to draw it with in one drag (`ellipse`, `rectangle`) or a few points to click round its edge (`path`, with Curvature) or along it (`line`, with the Pen), in mm where the picture lies once a lesson step imports it with File › Import Reference Image… (80 mm on its longer side, in the middle of the hoop, locked and faded under the drawing). Small highlights are retained. For a full illustration use the returned reference_drawing id with teach. Check left_out and compare the draft with the source.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "The picture's absolute path (PNG, JPEG, WebP or GIF)." },
                    "colors": { "type": "integer", "description": "How many colors to read it in, 2–10 (left out: found from the picture). Fewer colors, fewer shapes to draw." },
                    "most": { "type": "integer", "description": "The most shapes to give, 1–40 (default 24): the largest, in their order back to front." }
                },
                "required": ["path"]
            }
        }),
        json!({
            "name": "trace_image",
            "description": "Trace a raster logo (png, jpg, webp, gif, bmp, tiff) into stitchable shapes and add them (or start a new document with them). Flat logos trace exactly (edges, corners, circles); photos are posterized. Use `palette` to keep to the design's threads, and `threads` to snap the rest to a thread chart. The result says which colors are new_colors (each one more thread change) and how many trims the design had before and has after.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Absolute path of the image." },
                    "colors": { "type": "integer", "description": "Thread colors, 2–10. Default: found automatically." },
                    "width_mm": { "type": "number", "description": "Width of the whole image, mm (the traced shapes are narrower when a white margin is left out). Default: 80% of the hoop." },
                    "x_mm": { "type": "number", "description": "Center x (mm from hoop center). Default 0." },
                    "y_mm": { "type": "number", "description": "Center y. Default 0." },
                    "remove_background": { "type": "boolean", "description": "Leave out white areas. Default true." },
                    "threads": { "type": "string", "enum": thread_chart_ids(true), "description": "Snap colors to this thread chart (madeira: Madeira Polyneon 40; the others by maker and line). Default none." },
                    "palette": { "description": "Threads to keep to: \"design\" (the threads the design already uses) or a list of #rrggbb. A traced color near one (within palette_reach) becomes it, so the trace adds no thread change for it; the rest are new colors (snapped to `threads` if given).", "oneOf": [{ "type": "string", "enum": ["design"] }, { "type": "array", "items": { "type": "string" } }] },
                    "palette_reach": { "type": "number", "description": "How different a color may look from a palette thread and still become it (CIEDE2000: 2 barely visible, 10 a shade off, 20 clearly different). Default 10." },
                    "lines": { "type": "boolean", "description": "Trace thin lines as single lines (run/satin) instead of thin fills. Default false." },
                    "line_width_mm": { "type": "number", "description": "With lines: the widest line traced as a line. Default 1.5." },
                    "detail": { "type": "number", "description": "0–100, how closely outlines follow the pixels. Lower values also smooth fine texture in posterized fills when lines is off. Default 60." },
                    "speckle_mm": { "type": "number", "description": "Drop areas smaller than this across. Default 0.5." },
                    "replace": { "type": "boolean", "description": "Start a new document with only the trace, keeping the document settings (fabric, hoop, machine, preview color). Default false." }
                },
                "required": ["path"]
            }
        }),
        json!({
            "name": "add_outline",
            "description": "Give filled shapes an outline: a stroke along each shape's edge, as an object of its own (named \"<shape> (outline)\") with its own thread, stitch type and place in the sewing order, right after its shape to start with. It stays on the shape's edge when the shape is moved or reshaped. A running stitch unless kind says satin; change its stitch type, thread and width with set_object. Lines, text and shapes that already have an outline are left as they are.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "objects": { "description": "The shapes to outline: one (index or name) or a list of them.", "oneOf": [{ "type": "integer" }, { "type": "string" }, { "type": "array", "items": { "oneOf": [{ "type": "integer" }, { "type": "string" }] } }] },
                    "kind": { "type": "string", "enum": ["run", "satin"], "description": "How the outline is sewn. Default run." },
                    "width_mm": { "type": "number", "description": "How wide a satin outline is, centered on the edge. Default 2." },
                    "color": { "type": "string", "description": "Thread color #rrggbb. Default: a darker shade of each shape's thread." }
                },
                "required": ["objects"]
            }
        }),
        json!({
            "name": "break_into_columns",
            "description": "Break filled shapes sewn in satin into the columns they're sewn as, to see and adjust the route: each column becomes a two-rail satin object (its rails and rungs as paths), all in a group in the order ZigZag sews them. Satin columns one after another in one group, in the same thread and with the same settings, are sewn as one satin: in the order and direction they're in, the thread travelling on under the columns still to come and each column lapped under the one it ends against, so breaking a shape doesn't change how it's sewn. Afterwards reorder them with move_object, reshape their rails, or give one a trim with set_object to cut after it (the columns up to it are still one satin; a column with other settings of its own is sewn on its own). Text must be turned into shapes first.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "objects": { "description": "The satin shapes to break up: one (index or name) or a list of them.", "oneOf": [{ "type": "integer" }, { "type": "string" }, { "type": "array", "items": { "oneOf": [{ "type": "integer" }, { "type": "string" }] } }] }
                },
                "required": ["objects"]
            }
        }),
        json!({
            "name": "break_apart_applique",
            "description": "Break appliqués into their steps, each an object of its own (Stitch › Appliqué › Break Apart Appliqué): the outline on the appliqué fabric (only with applique_material), the placement line, the tack-down (none with an E or V stitch cover, or applique_tack off) and the cover, sewn as before with the machine stopping after each but the last, so each step can have its own thread and place in the order. With `together` and more than one appliqué (or steps broken apart before), sew like steps of all of them one after another instead (Stitch › Appliqué › Sew Appliqué Steps Together): any outlines with a stop after each, then every placement line, one stop, every tack-down, one stop, every cover, so the hoop comes off twice for all of them. With `one_piece_at_a_time` as well, a stop after each tack-down instead of after the last (Sew Appliqué Steps Together › One Piece at a Time), for fabric laid down and tacked a piece at a time, and after each cover but the last of the pieces that have no tack-down; sewing steps together again switches between the two. Lettering set to appliqué works too: it becomes outlines, with `together` a shape for each letter, each letter a piece of its own. Not for appliqués whose stitches were edited by hand.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "objects": { "description": "The appliqués (or their steps): one (index or name) or a list of them.", "oneOf": [{ "type": "integer" }, { "type": "string" }, { "type": "array", "items": { "oneOf": [{ "type": "integer" }, { "type": "string" }] } }] },
                    "together": { "type": "boolean", "description": "Sew like steps of all of them one after another (default false: each appliqué's steps in its own group, where it was)." },
                    "one_piece_at_a_time": { "type": "boolean", "description": "With `together`: a stop after each tack-down, so each piece of fabric is laid down just before it's tacked (default false: one stop after the last tack-down, all the fabric laid down at once)." }
                },
                "required": ["objects"]
            }
        }),
        json!({
            "name": "add_applique_around",
            "description": "Put an appliqué piece under a design (Stitch › Appliqué › Add Appliqué Around, PE-Design's Applique Wizard output Add): one new appliqué object whose outline is the objects' together, grown by `distance_mm` with rounded corners and its holes filled, sewn just before the first of them. The objects stay as they are. With set_object, applique_distance_mm changes the distance afterwards, and its steps are set like any appliqué's (applique_cover, applique_tack, applique_material, applique_place_twice).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "objects": { "description": "The design to put the piece under: one (index or name) or a list of them.", "oneOf": [{ "type": "integer" }, { "type": "string" }, { "type": "array", "items": { "oneOf": [{ "type": "integer" }, { "type": "string" }] } }] },
                    "distance_mm": { "type": "number", "description": "How far the piece reaches past the design, mm (0.5 to 30; default 3)." }
                },
                "required": ["objects"]
            }
        }),
        json!({
            "name": "measure_stitching",
            "description": "Measure how cleanly satin stitching comes out, to tell whether a change made it better. Call it before a change and again after, passing the first call's `measures` as `before`: it says which numbers moved and gives a verdict (better, worse, mixed or same). It plans just the objects given, on their own, with the document's settings, and counts what shows in the thread; less of each is better: trims (and trims_needed, the cuts the shape can't be sewn without, one fewer than its separate parts), travel_showing (travel stitches lying across finished stitching), stitches_outside (needle points more than 0.6 mm past the outline), stitches_leaving_shape (stitches that cross out of the shape and back), bare_mm2 (cloth inside the outline no thread covers), crowded_needle_points (four or more within 0.25 mm: the narrow end of a fan), seams (places a stroke is sewn in pieces and the stitch direction jumps), piled_mm2 (satin three columns deep), stitches_off_square (stitches more than 30° from square across their column), stitches_off_edge (the same against the shape's own edge), worst_lean_deg, pointed_ends (column ends that come to a point) and filled_parts (parts that couldn't be made columns and are filled instead). `faults` names the ones that aren't zero. A filled shape sewn in satin is held to its own outline. Columns broken out of a shape (break_into_columns) have no outline left to be held to: before breaking it, duplicate the shape and set the copy's kind to skip (kept, not sewn), then pass the copy as `within`; without one, the measures that need an outline are null. These are measures, not eyes: stitches outside the shape, bare cloth, piled satin and seams are counted well, a fan of stitches into a corner poorly, so look at render_preview too. check_design lists the design-wide problems (hoop fit, sizes, stitch lengths).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "objects": { "description": "The satin objects to measure together: one (index or name) or a list. Left out: every satin in the design.", "oneOf": [{ "type": "integer" }, { "type": "string" }, { "type": "array", "items": { "oneOf": [{ "type": "integer" }, { "type": "string" }] } }] },
                    "within": { "description": "Filled shapes whose outlines the stitching should cover and stay inside, besides the measured shapes' own: the unsewn copy of a shape that was broken into columns.", "oneOf": [{ "type": "integer" }, { "type": "string" }, { "type": "array", "items": { "oneOf": [{ "type": "integer" }, { "type": "string" }] } }] },
                    "before": { "type": "object", "description": "The `measures` of an earlier call, to compare with." }
                }
            },
            "annotations": { "readOnlyHint": true }
        }),
        json!({
            "name": "create_outlines",
            "description": "Turn text into plain shapes (Type › Create Outlines): its letters' outlines as one object that's no longer text, so it can be broken into columns (break_into_columns) or edited point by point (edit_path). It keeps its stitch settings and thread; the wording, font and size can't be changed afterwards.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "objects": { "description": "The text objects: one (index or name) or a list of them.", "oneOf": [{ "type": "integer" }, { "type": "string" }, { "type": "array", "items": { "oneOf": [{ "type": "integer" }, { "type": "string" }] } }] }
                },
                "required": ["objects"]
            }
        }),
        json!({
            "name": "convert_trace",
            "description": "Make a live trace ordinary objects (Convert to Stitches). An image traced or placed as a photo in Trace Image stays live, so the person can reopen the picture and trace it again: its objects say `live_trace`, and of a traced path only the thread can be set. Converted, its paths are edited like any others, and a photo becomes stitches to edit one by one (edit_stitches); the picture and the trace's settings go, and it can't be traced again. So convert only when what's asked for needs it.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "objects": { "description": "Any object of each trace: one (index or name) or a list of them. The whole trace is converted.", "oneOf": [{ "type": "integer" }, { "type": "string" }, { "type": "array", "items": { "oneOf": [{ "type": "integer" }, { "type": "string" }] } }] }
                },
                "required": ["objects"]
            }
        }),
        json!({
            "name": "get_path",
            "description": "An object's outline as its points, to read before edit_path: its subpaths in the path's order, each open or closed, each point with its place in mm (the design's coordinates, as center_mm in get_design) and its curve handles where it has them. For a two-rail satin (what break_into_columns makes) each subpath says whether it's a rail or a rung: the stitches run from rail to rail, and each rung fixes where on the two rails one stitch lands. Subpaths and points are counted from 1.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "object": { "description": "Index or name.", "oneOf": [{ "type": "integer" }, { "type": "string" }] }
                },
                "required": ["object"]
            }
        }),
        json!({
            "name": "edit_path",
            "description": "Change an object's outline point by point (the Direct Selection and Pen tools' edits), all in one undo step: move a point, bend the curve at one, add one, delete one, add a subpath or delete one. On a two-rail satin this is how a column is adjusted: move a rail's points to widen, narrow or straighten it, move a rung's two ends to turn the stitches there, add a rung (a two-point subpath crossing both rails) where the stitches should be held to an angle, or delete one that twists them. Read the points with get_path first; numbers are as it gives them (from 1) and refer to the path as it is before this call's edits when there's one edit; with several, each edit sees the ones before it. Text must be made outlines first (create_outlines). Check the result with check_design or render_preview.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "object": { "description": "Index or name.", "oneOf": [{ "type": "integer" }, { "type": "string" }] },
                    "edits": {
                        "type": "array",
                        "description": "The edits, applied in order.",
                        "items": {
                            "type": "object",
                            "properties": {
                                "op": { "type": "string", "enum": ["move", "handles", "insert", "delete", "add_subpath", "delete_subpath"], "description": "move: a point (its handles go with it) to to_mm, or by by_mm. handles: the ends of a point's curve handles, in_mm and out_mm (null: none on that side; left out: as it is); with the point between them on one line, the outline is smooth there. insert: a new point on the segment after point `after` (0: before the first point of an open subpath is not allowed; use the segment after 1), at the middle of the segment (or at t along it) keeping its shape, or at at_mm as a corner. delete: a point. add_subpath: a new subpath through points_mm (a rung is two points, one just outside each rail). delete_subpath: a whole subpath (not a satin's rail)." },
                                "subpath": { "type": "integer", "description": "Which subpath, from 1 (all but add_subpath). May be left out when the object has only one." },
                                "point": { "type": "integer", "description": "Which point of it, from 1 (move, handles, delete)." },
                                "after": { "type": "integer", "description": "insert: the point the new one comes after (the last point of a closed subpath: between it and the first)." },
                                "to_mm": { "type": "array", "items": { "type": "number" }, "description": "move: where to, [x, y]." },
                                "by_mm": { "type": "array", "items": { "type": "number" }, "description": "move: how far, [dx, dy]." },
                                "in_mm": { "type": ["array", "null"], "items": { "type": "number" }, "description": "handles: the end of the handle toward the point before, [x, y], or null for none." },
                                "out_mm": { "type": ["array", "null"], "items": { "type": "number" }, "description": "handles: the end of the handle toward the point after, [x, y], or null for none." },
                                "at_mm": { "type": "array", "items": { "type": "number" }, "description": "insert: where, [x, y], as a corner. Left out: on the segment, keeping its shape." },
                                "t": { "type": "number", "description": "insert: how far along the segment, between 0 and 1 (its curve's parameter; not with at_mm). Default 0.5." },
                                "points_mm": { "type": "array", "items": { "type": "array", "items": { "type": "number" } }, "description": "add_subpath: its points, [[x, y], …], two or more." },
                                "closed": { "type": "boolean", "description": "add_subpath: closed. Default false." }
                            },
                            "required": ["op"]
                        }
                    }
                },
                "required": ["object", "edits"]
            }
        }),
        json!({
            "name": "narrow_to_satin",
            "description": "Object › Path › Narrow to Satin Width: draw a filled stroke in to the width one satin stitch sews (8 mm) wherever it's wider, both edges toward its middle, and leave the rest of it as it is. A stroke set to satin that's wider than that is sewn in rows that turn with it, each row broken into shorter stitches (get_design's problems say so); narrowed, it's a plain satin with one stitch right across. Not text, and not a shape that isn't one stroke (a disc, a T).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "objects": { "description": "The shapes to narrow: one (index or name) or a list of them.", "oneOf": [{ "type": "integer" }, { "type": "string" }, { "type": "array", "items": { "oneOf": [{ "type": "integer" }, { "type": "string" }] } }] }
                },
                "required": ["objects"]
            }
        }),
        json!({
            "name": "distort",
            "description": "Object › Distort & Transform (Illustrator's effects) on objects' outlines: free-distort (the corners of the box round it moved, everything inside going with them), pucker-bloat (anchors pulled out into points, or the sides bulged out between them), roughen (a ragged edge: fur, grass, a torn patch), transform (scale, turn, reflect and move, with copies each made from the last: a ring of petals, a row of steps), tweak (anchors and handles nudged at random: hand-drawn), twist (turned about the middle, less toward the corners) and zig-zag (ridges along every segment: a stamp's edge, a wave). The effect stays live with the object (get_design's `effect`): call again to change its settings, or with effect \"none\" to get the outline as drawn back; moving, turning and scaling keep it, and edit_path makes what it drew the shape. One effect an object: another replaces it. Text must be outlines first (create_outlines). Look at the result with render_preview: distorted outlines can be too fine to sew.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "objects": { "description": "One object (index or name) or a list of them.", "oneOf": [{ "type": "integer" }, { "type": "string" }, { "type": "array", "items": { "oneOf": [{ "type": "integer" }, { "type": "string" }] } }] },
                    "effect": { "type": "string", "enum": ["free-distort", "pucker-bloat", "roughen", "transform", "tweak", "twist", "zig-zag", "none"] },
                    "settings": { "type": "object", "description": "The effect's settings; any left out are its usual ones. free-distort: corners, the box's four corners [[x, y] × 4] from top left clockwise as shares of the box (as drawn: [[0,0],[1,0],[1,1],[0,1]]). pucker-bloat: amount, −200 (pucker) to 200 (bloat). roughen: size (how far points move: percent of the box's size, or mm with relative false; default 3 %), relative (default true), detail (points per cm; default 4), points (\"smooth\" or \"corner\"), seed. transform: scale_h and scale_v (percent), move_h and move_v (mm), rotate (degrees clockwise), copies (0 to 1000), reflect_x, reflect_y, reference (the point of the box it works about, 0 top left to 8 bottom right; 4, the center, by default), random, seed. tweak: h and v (percent of the box's width and height, or mm with relative false; default 5 %), relative, anchors, in, out (which are moved: the anchors, their in and out handles), seed. twist: angle (degrees clockwise). zig-zag: size (mm, or percent with relative true; default 1 mm), relative, ridges (per segment; default 4), points (\"smooth\" or \"corner\")." },
                    "together": { "type": "boolean", "description": "Several objects distorted as one shape, by the box round them all, instead of each by its own. Default false." }
                },
                "required": ["objects", "effect"]
            }
        }),
        json!({
            "name": "get_stitches",
            "description": "An object's needle points as they'll be sewn, to read before edit_stitches (Stitch › Edit Stitches): each run of them (one piece of thread), each point as [number, x, y] in mm, numbered from 1 along its run. By default only the stitching on top (a fill's rows, the stitches across a satin); with underlay true, the underlay beneath it and the thread carried under the object from one part to the next as well, marked [number, x, y, \"underlay\"] or […, \"travel\"]. Points are numbered among all of the run's either way. An appliqué's top stitching is its satin cover; its placement line and tack-down come with underlay true, and a run sewn after one of its machine stops says after_stop. An object has hundreds or thousands: give near_mm (and radius_mm) for the ones round a spot; at most 800 come back.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "object": { "description": "Index or name.", "oneOf": [{ "type": "integer" }, { "type": "string" }] },
                    "underlay": { "type": "boolean", "description": "Underlay and carried thread too. Default false." },
                    "near_mm": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2, "description": "Only the points within radius_mm of here, [x, y]." },
                    "radius_mm": { "type": "number", "description": "With near_mm. Default 5." }
                },
                "required": ["object"]
            },
            "annotations": { "readOnlyHint": true }
        }),
        json!({
            "name": "edit_stitches",
            "description": "Move, add or take out an object's needle points one by one (Stitch › Edit Stitches), all in one undo step: for a stitch that lands badly, a gap, a point poking out of an edge, not for reshaping, which is the outline's or a setting's to do. The object stays what it is (a fill, a satin, with its shape and settings) and from then on is sewn exactly as edited: get_design lists it with `stitches_edited_by_hand`, and changing its outline or a stitch setting afterwards makes its stitches again and loses the edits. Read the points with get_stitches first; numbers are as it gives them, and each edit sees the ones before it. At most 2,000 edits a call. discard true gives the object's stitches back to its shape and settings instead. An appliqué keeps the machine stops between its steps. Not for text, tartan or objects sewn in several threads; a manual-stitch object's points are its outline (edit_path).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "object": { "description": "Index or name.", "oneOf": [{ "type": "integer" }, { "type": "string" }] },
                    "edits": {
                        "type": "array",
                        "description": "The edits, applied in order.",
                        "items": {
                            "type": "object",
                            "properties": {
                                "op": { "type": "string", "enum": ["move", "insert", "delete"], "description": "move: a point to to_mm, or by by_mm. insert: a new point after point `after`, at at_mm or half way to the next. delete: a point." },
                                "run": { "type": "integer", "description": "Which run, from 1. May be left out when the object has only one." },
                                "point": { "type": "integer", "description": "Which point of it, from 1 (move, delete)." },
                                "after": { "type": "integer", "description": "insert: the point the new one comes after." },
                                "to_mm": { "type": "array", "items": { "type": "number" }, "description": "move: where to, [x, y]." },
                                "by_mm": { "type": "array", "items": { "type": "number" }, "description": "move: how far, [dx, dy]." },
                                "at_mm": { "type": "array", "items": { "type": "number" }, "description": "insert: where, [x, y]. Left out: half way to the next point." }
                            },
                            "required": ["op"]
                        }
                    },
                    "discard": { "type": "boolean", "description": "Discard Stitch Edits: the object's stitches are made from its shape and settings again. No edits with it." }
                },
                "required": ["object"]
            }
        }),
        json!({
            "name": "round_corners",
            "description": "Round (or chamfer) the sharp corners of objects' outlines. Each corner rounds as far as its sides allow, so neighbouring cuts never overlap. Satin and fill stitch more cleanly round sharp corners.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "objects": { "description": "The objects to round: one (index or name) or a list of them.", "oneOf": [{ "type": "integer" }, { "type": "string" }, { "type": "array", "items": { "oneOf": [{ "type": "integer" }, { "type": "string" }] } }] },
                    "radius_mm": { "type": "number", "description": "Corner radius. Default 1.5." },
                    "kind": { "type": "string", "enum": ["round", "inverted", "chamfer"], "description": "Default round." }
                },
                "required": ["objects"]
            }
        }),
        json!({
            "name": "simplify",
            "description": "Simplify objects' outlines: fewer points, smooth curves (Illustrator's and VectorCraft's Simplify). Fewer points stitch more smoothly, especially traced artwork. Corners stay corners.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "objects": { "description": "The objects to simplify: one (index or name) or a list of them.", "oneOf": [{ "type": "integer" }, { "type": "string" }, { "type": "array", "items": { "oneOf": [{ "type": "integer" }, { "type": "string" }] } }] },
                    "level": { "type": "number", "description": "0–100: 0 for the fewest points, 100 to stay closest to the original (each 10 halves how far the outline may move; 50 is 1 pt). Default: Auto, the level for the objects' size." }
                },
                "required": ["objects"]
            }
        }),
        json!({
            "name": "clean_up",
            "description": "Clean up the whole document (Object > Path > Clean Up): remove stray points (objects with one point or no size), objects too small to sew, and extra points (points on top of each other, points in the middle of straight lines). Lettering is left alone. Says what it removed.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "stray_points": { "type": "boolean", "description": "Default true." },
                    "tiny_objects": { "type": "boolean", "description": "Default true." },
                    "tiny_mm": { "type": "number", "description": "With tiny_objects: remove objects smaller than this across. Default 1." },
                    "extra_points": { "type": "boolean", "description": "Default true." },
                    "dry_run": { "type": "boolean", "description": "Only count what it would remove. Default false." }
                }
            }
        }),
        json!({
            "name": "fix_issues",
            "description": "Fix every issue that has a fix needing no judgement, as the Issues list's Fix button does (Stitch > Fix Issues), with no agent: a fill too small or a stroke satin too thin sewn as Run, a narrow fill or small lettering in fill set to Satin, a satin too wide given auto split, satin needle holes bunched given short stitches, tiny stitches joined (the shortest stitch back to 0.3 mm), overlapping objects not sewn twice, long uncut jumps cut, the design centered in the hoop, turned when that fits it, or moved to a bigger hoop of its machine. Objects with stitches edited by hand are left alone, and lettering is never set to Run. A round that makes things worse is taken back. One undo step. Call it first when asked to fix or review a design, then look at what it returns as `left`: those need judgement.",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "simplify_design",
            "description": "Simplify the whole design so it is quicker and easier to sew (Stitch > Simplify Design): merge the threads most alike down to a number, take out details too small to sew well, sew across short gaps instead of trimming, and sew each thread together. Give only what you want changed. Returns what the design costs to sew before and after (threads, thread changes, trims, stitches, minutes) and what was merged or removed. One undo step.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "threads": { "type": "integer", "minimum": 1, "description": "Merge the threads most alike until this many are left. Each pair becomes the one that sews more (a real thread, not a blend). Default: keep them all." },
                    "min_size_mm": { "type": "number", "description": "Remove objects smaller than this across, 0–10 mm (lettering is left alone). Default 0: none." },
                    "connect_mm": { "type": "number", "description": "Sew across gaps up to this long instead of cutting the thread, 0–10 mm (the document's connect_mm; never lowered). Default: leave it. To lower it, to go past 10 mm, or to set blend_mm, use set_document." },
                    "group_colors": { "type": "boolean", "description": "Reorder so each thread sews in as few goes as the layering allows. Default true." },
                    "unite": { "type": "string", "enum": ["off", "similar", "all"], "description": "Make one shape of objects that touch, sew one after another and share a thread (after any merging and regrouping), so nothing is sewn under or between them. similar: only objects with the same stitch type (fill with fill, satin with satin), so a satin detail on a fill stays. all: whatever they are sewn as; fewest stitches, but detail in the same thread is lost. Lettering and locked objects are left alone. Default off." },
                    "dry_run": { "type": "boolean", "description": "Only report what it would come to. Default false." }
                }
            }
        }),
        json!({
            "name": "batch",
            "description": "Run several tool calls in one go, in order. Atomic by default: if any step fails nothing changes, and the whole batch is one undo step. When a step fails, its error says why (and which earlier step removed or renamed an object it names) and gives the step as it was sent: fix that step, or leave it out, and send the batch again. A string argument \"$N.field\" (e.g. \"$0.added.0.name\") is replaced by that field of step N's JSON result; write \"$$\" for a literal \"$\". A step is {\"tool\": name, \"arguments\": {…}}. open_file, new_document, switch_document, make_editable and undo can't run in an atomic batch, nor a batch in a batch. The stitches are planned once, at the end (and before any step that reads them: get_design, render_preview, check_design, export), so stitch counts in other steps' results are from before the batch.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "steps": {
                        "type": "array",
                        "maxItems": 256,
                        "items": {
                            "type": "object",
                            "properties": {
                                "tool": { "type": "string" },
                                "arguments": { "type": "object" }
                            },
                            "required": ["tool"]
                        }
                    },
                    "atomic": { "type": "boolean", "description": "Roll everything back if a step fails, and undo as one step. False: stop at the step that fails and keep the ones before it. Default true." },
                    "label": { "type": "string", "description": "What the batch did, shown to the person." }
                },
                "required": ["steps"]
            }
        }),
    ];
    // Hints for clients: which tools only read, and which can lose work.
    for t in &mut tools {
        let name = t["name"].as_str().unwrap_or("").to_string();
        let read_only = only_reads(&name);
        // Every tool that changes the design can answer in a line.
        if !read_only && name != "make_picture" {
            t["inputSchema"]["properties"]["terse"] = json!({
                "type": "boolean",
                "description": if name == "batch" {
                    "Answer in a few lines instead of every step's full result: ok, how many steps ran, the names of objects added, the results of steps that only read (get_design, check_design, …), and new_problems (design problems that weren't there before the batch). Later steps can still use earlier results. Default false."
                } else {
                    "Answer in a line instead of the full result: ok, the names of any objects added, and new_problems (design problems that weren't there before this call). Default false."
                }
            });
        }
        let destructive = matches!(
            name.as_str(),
            "delete_object" | "open_file" | "export" | "export_names" | "export_sizes" | "save"
        );
        if t.get("annotations").is_none() {
            t["annotations"] = if read_only {
                json!({ "readOnlyHint": true })
            } else {
                json!({ "readOnlyHint": false, "destructiveHint": destructive })
            };
        }
    }
    tools.push(json!({
        "name": "send_to_skitch",
        "description": "Send the design to the connected Brother Skitch, for a document whose machine is a Skitch or that has none (the studio's Skitch window connects; ask the person to connect there first if machine_status says it isn't). The window then walks the person through tracing the outline and sewing. Check the design and get the person's go-ahead first.",
        "inputSchema": { "type": "object", "properties": {} },
        "annotations": { "destructiveHint": false, "openWorldHint": true }
    }));
    tools.push(json!({
        "name": "send_to_machine",
        "description": "Send the design straight to the document's machine, however ZigZag reaches it: a Brother Skitch over Bluetooth (as send_to_skitch); a Brother or Baby Lock machine with Wireless LAN over the network (link brother-wlan or brother-wifi in list_machines), which gets the file in its Wi-Fi pocket; or a Brother or Baby Lock machine plugged into the computer by its USB cable (link brother-usb, and brother-wlan machines too), where it shows up as a drive and gets the file in its format. (A USB stick isn't sent to: use export.) The studio's Send to Machine window finds the machines and drives; pass `host` or `drive` to pick one (machine_status lists them), else the one chosen or the only one there. Check the design and get the person's go-ahead first.",
        "inputSchema": { "type": "object", "properties": {
            "host": { "type": "string", "description": "A machine on the network: its address, as machine_status lists it." },
            "drive": { "type": "string", "description": "A machine on its USB cable: its drive's name or path, as machine_status lists it." }
        } },
        "annotations": { "destructiveHint": false, "openWorldHint": true }
    }));
    tools.push(json!({
        "name": "machine_status",
        "description": "How the document's machine is doing. For a Skitch: connected or not, what it's doing, any error and what to do about it, which thread is on and which comes next, and how far through the design it is. For a machine sent to over Wi-Fi or by USB: the machines found on the network (address, name, sewing field, free memory), the machines plugged in by USB cable (as drives), the one chosen, and how the last send went.",
        "inputSchema": { "type": "object", "properties": {} },
        "annotations": { "readOnlyHint": true }
    }));
    Value::Array(tools)
}


impl Studio {
    /// `export` as template: the printable PDF, its options checked first.
    fn tool_export_template(&mut self, args: &Value, path: &std::path::Path) -> Result<ToolResult, String> {
        use zigzag::formats::template::{self, MARGIN_DEFAULT_MM, MARGIN_MAX_MM, Outline, Paper, SheetError};
        // (Present but not a string is refused, not taken for the default.)
        let shape = match args.get("outline").map(|v| v.as_str().ok_or(v)) {
            None | Some(Ok("contour")) => Outline::Contour,
            Some(Ok("rectangle")) => Outline::Rectangle,
            Some(Ok(o)) => return Err(format!("outline must be contour or rectangle, not {o:?}")),
            Some(Err(v)) => return Err(format!("outline must be contour or rectangle, not {v}")),
        };
        let paper = match args.get("paper").map(|v| v.as_str().ok_or(v)) {
            None | Some(Ok("a4")) => Paper::A4,
            Some(Ok("letter")) => Paper::Letter,
            Some(Ok(p)) => return Err(format!("paper must be a4 or letter, not {p:?}")),
            Some(Err(v)) => return Err(format!("paper must be a4 or letter, not {v}")),
        };
        let margin = match args.get("margin_mm") {
            None => MARGIN_DEFAULT_MM,
            Some(v) => match v.as_f64() {
                Some(m) if (0.0..=MARGIN_MAX_MM).contains(&m) => m,
                Some(_) => return Err(SheetError::MarginOutOfRange.to_string()),
                None => return Err("margin_mm must be a number".into()),
            },
        };
        let colors = match args.get("colors") {
            None => true,
            Some(v) => v.as_bool().ok_or_else(|| format!("colors must be true or false, not {v}"))?,
        };
        // (The person's own design, not a lesson's copy, as `export_to` does.)
        self.teach_own_design();
        self.write_template(path, shape, margin, paper, colors).map_err(|e| format!("{e:#}"))?;
        let b = template::stitch_bounds(&self.ed.design);
        let shape = if shape == Outline::Contour { "contour" } else { "rectangle" };
        Ok(ToolResult::text(format!(
            "Wrote {}: a template {} \u{d7} {} mm, {shape}, margin {margin} mm, {}, {}. Print it at actual size (100%).",
            path.display(),
            b.width().round() as i64,
            b.height().round() as i64,
            paper.name(),
            if colors { "in color" } else { "black and white" },
        )))
    }
}

impl Studio {
    /// The open documents, for list_documents.
    /// Where a path an agent gave for a file it writes is: an absolute one
    /// as it is, `~/…` in the home folder, and anything else (a file name
    /// alone, or a folder and a name) in the exports folder chosen in
    /// Settings, which is made if it isn't there. Climbing out of it with
    /// `..` is refused.
    /// Resolve an agent-provided output path without creating directories yet:
    /// returns `(resolved_path, in_exports_folder)`. Absolute paths stay as
    /// given, `~/…` resolves under the home folder (rejecting bare `~`, `~/`,
    /// leading extra slashes, or `..` traversal), and relative file/subpath
    /// names resolve under the Settings exports folder.
    pub(crate) fn resolve_agent_path(&self, given: &str) -> Result<(PathBuf, bool), String> {
        use std::path::Component;
        let given = given.trim();
        if given.is_empty() {
            return Err("the path is empty".into());
        }
        if given == "~" {
            return Err("give a file name after ~/ (not ~ alone)".into());
        }
        if let Some(rest) = given.strip_prefix("~/").or_else(|| given.strip_prefix("~\\")) {
            let rel = PathBuf::from(rest);
            if rest.is_empty()
                || rest.starts_with(['/', '\\'])
                || rel.as_os_str().is_empty()
                || !rel.components().all(|c| matches!(c, Component::Normal(_)))
            {
                return Err("give a valid relative path after ~/ (without .. or extra leading slashes)".into());
            }
            let h = crate::settings::home_dir()
                .ok_or("there is no home folder for ~ to stand for: give an absolute path")?;
            return Ok((h.join(rel), false));
        }
        let p = PathBuf::from(given);
        if p.is_absolute() {
            return Ok((p, false));
        }
        if !p.components().all(|c| matches!(c, Component::Normal(_))) {
            return Err("give an absolute path, or a file name alone for the exports folder (without .. or a drive)".into());
        }
        let dir = self
            .prefs
            .exports_folder()
            .ok_or("there is no exports folder (Settings › Agent › Exports): give an absolute path")?;
        Ok((dir.join(&p), true))
    }

    fn ensure_agent_parent(path: &std::path::Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("couldn't make the exports folder {}: {e}", parent.display()))?;
        }
        Ok(())
    }

    /// Resolve an agent path and ensure its parent folder exists when it lies
    /// inside the exports folder.
    pub(crate) fn agent_path(&self, given: &str) -> Result<PathBuf, String> {
        let (out, in_exports) = self.resolve_agent_path(given)?;
        if in_exports {
            Self::ensure_agent_parent(&out)?;
        }
        Ok(out)
    }

    fn documents_json(&self) -> Value {
        let front = self.active_tab();
        let remote = matches!(self.agent.caller, Caller::Remote(_));
        json!({
            "documents": self.tab_infos().iter().enumerate().map(|(i, t)| json!({
                "index": i,
                "name": t.name,
                "file": (!remote)
                    .then(|| t.path.as_ref().map(|p| p.display().to_string()))
                    .flatten(),
                "unsaved_changes": t.modified,
                "in_front": i == front,
            })).collect::<Vec<_>>(),
        })
    }





    /// Make the ticked changes on the card of choices at line `k` of the
    /// chat: their steps in one batch (all or nothing, one undo step).
    pub(crate) fn apply_choices(&mut self, k: usize) {
        use crate::agent::Entry;
        let Some(Entry::Choices {
            choices, applied, ..
        }) = self.agent.log.get(k)
        else {
            return;
        };
        if applied.is_some() || self.agent.running() {
            return;
        }
        // (The one clicked: a card asks for one choice.)
        let picked: Vec<&crate::agent::Choice> =
            choices.iter().filter(|c| c.picked).take(1).collect();
        if picked.is_empty() {
            return;
        }
        let labels: Vec<String> = picked.iter().map(|c| c.label.clone()).collect();
        // Keeping it as it is: nothing to make; the card closes.
        if picked
            .iter()
            .all(|c| c.steps.as_array().is_none_or(|s| s.is_empty()))
        {
            if let Some(Entry::Choices { applied, .. }) = self.agent.log.get_mut(k) {
                *applied = Some(labels);
            }
            // (The card says so.)
            return;
        }
        let steps: Vec<Value> = picked
            .iter()
            .flat_map(|c| c.steps.as_array().cloned().unwrap_or_default())
            .collect();
        self.ed.person_choosing = true;
        let r = self.run_tool(
            "batch",
            &json!({ "steps": steps, "label": format!("Applied {}", labels.join(", ")) }),
        );
        self.ed.person_choosing = false;
        if r.is_error {
            let said = serde_json::from_str::<Value>(&text_of(&r))
                .ok()
                .and_then(|v| v["error"].as_str().map(str::to_string))
                .unwrap_or_else(|| text_of(&r));
            self.agent
                .log
                .push(Entry::Info(format!("Couldn't apply that: {said}")));
            return;
        }
        if let Some(Entry::Choices { applied, .. }) = self.agent.log.get_mut(k) {
            *applied = Some(labels.clone());
        }
        self.agent
            .log
            .push(Entry::Info(format!("Applied {}.", labels.join(", "))));
        self.agent_changed();
    }

    /// ask_teach_or_do: a card in the chat asking whether to show how the
    /// thing is done or to do it (see `Studio::answer_teach_or_do`). Not
    /// asked where the answer is known already.
    fn tool_ask_teach_or_do(&mut self, args: &Value) -> Result<ToolResult, String> {
        use crate::agent::{Asked, Entry};
        let task = args
            .get("task")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .ok_or("needs `task`: what they asked for, in a few words")?;
        let not = |why: &str| Ok(ToolResult::json(&json!({ "asked": false, "note": why })));
        if self.prefs.teaching {
            return not("Teaching mode is on, so there's nothing to ask: show it with teach.");
        }
        let log = &self.agent.log;
        // Their last message, and what stood just before it.
        let you = log.iter().rposition(|e| matches!(e, Entry::You(_)));
        if let Some(Entry::You(text)) = you.map(|i| &log[i])
            && crate::teach::asks_to_be_taught(text)
        {
            return not("They asked to be taught, so there's nothing to ask: show it with teach.");
        }
        match you.and_then(|i| i.checked_sub(1)).map(|i| &log[i]) {
            Some(Entry::TeachOrDo { asked: Asked::Teach, .. }) => {
                return not("They've just answered that: Teach me. Show it with teach.");
            }
            Some(Entry::TeachOrDo { asked: Asked::Do, .. }) => {
                return not("They've just answered that: Do it. Make the change with the tools.");
            }
            _ => {}
        }
        if log[you.map_or(0, |i| i + 1)..]
            .iter()
            .any(|e| matches!(e, Entry::TeachOrDo { asked: Asked::Open, .. }))
        {
            return not("That's asked already, in this reply: end it, and wait for their answer.");
        }
        self.agent.log.push(Entry::TeachOrDo {
            task: task.to_string(),
            asked: Asked::Open,
        });
        Ok(ToolResult::json(&json!({
            "asked": true,
            "note": "The question is in the chat, with a button for each answer. End your reply now, in a line at most, without doing or showing anything: their answer comes as their next message.",
        })))
    }

    fn tool_offer_choices(&mut self, args: &Value) -> Result<ToolResult, String> {
        /// Steps a choice can't have: what reaches outside this document
        /// or its history.
        const NOT: [&str; 19] = [
            "teach",
            "make_editable",
            "ask_teach_or_do",
            "redo",
            "open_file",
            "new_document",
            "switch_document",
            "save",
            "export",
            "export_names",
            "export_sizes",
            "send_to_skitch",
            "send_to_machine",
            "undo",
            "batch",
            "offer_choices",
            "start_variants",
            "save_variant",
            "make_picture",
        ];
        let known: Vec<&str> = cached_tool_specs()
            .as_array()
            .map(|a| a.iter().filter_map(|t| t["name"].as_str()).collect())
            .unwrap_or_default();
        let list = args
            .get("choices")
            .and_then(Value::as_array)
            .filter(|a| (1..=4).contains(&a.len()))
            .ok_or("`choices` must be a list of 1 to 4 choices (keep it to the few that matter: doing them all, and keeping it as it is, are added)")?;
        let mut choices = Vec::new();
        for (k, c) in list.iter().enumerate() {
            let said = |why: &str| format!("choice {}: {why}", k + 1);
            let label = c
                .get("label")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .ok_or_else(|| said("needs a `label`"))?;
            let steps = c
                .get("steps")
                .and_then(Value::as_array)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| said("needs `steps`: [{tool, arguments}, …]"))?;
            for st in steps {
                let tool = st.get("tool").and_then(Value::as_str).unwrap_or("");
                if !known.iter().any(|&t| t == tool) {
                    return Err(said(&format!("there's no tool `{tool}`")));
                }
                if NOT.contains(&tool) || only_reads(tool) {
                    return Err(said(&format!("`{tool}` can't be a step of a choice")));
                }
                // (Found out now, while there's someone to put it right:
                // not when the person clicks.)
                let a = st.get("arguments").cloned().unwrap_or_else(|| json!({}));
                check_args(zigzag::editor::tools::agent::Agent::tool_specs(self), tool, &without_refs(&a)).map_err(|e| said(&e))?;
                for key in ["object", "objects"] {
                    let named = match a.get(key) {
                        Some(Value::Array(list)) => list.clone(),
                        Some(v) if !v.is_null() => vec![v.clone()],
                        _ => Vec::new(),
                    };
                    for v in named
                        .iter()
                        .filter(|v| !is_ref(v) && v.as_str() != Some("all"))
                    {
                        self.resolve(Some(v)).map_err(|e| said(&e))?;
                    }
                }
            }
            // By name, where a name says which: a place in the sewing
            // order may be another object's by the time it's clicked.
            let steps: Vec<Value> = steps.iter().map(|st| self.pinned(st)).collect();
            let steps = &steps;
            choices.push(crate::agent::Choice {
                label: label.to_string(),
                detail: c
                    .get("detail")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                steps: Value::Array(steps.clone()),
                picked: false,
            });
        }
        let text = |k: &str| {
            args.get(k)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .map(str::to_string)
                .ok_or(format!(
                    "`{k}` is required: a clear title, and the question you ask"
                ))
        };
        let (title, question) = (text("title")?, text("question")?);
        // All of them at once, when they go together: two or more, and no
        // two setting the same thing differently.
        if choices.len() >= 2
            && args.get("combine").and_then(Value::as_bool) != Some(false)
            && combinable(&choices)
        {
            let steps: Vec<Value> = choices
                .iter()
                .flat_map(|c| c.steps.as_array().cloned().unwrap_or_default())
                .collect();
            choices.push(crate::agent::Choice {
                label: ALL.into(),
                detail: String::new(),
                steps: Value::Array(steps),
                picked: false,
            });
        }
        // Always a way out: no one is made to decide.
        choices.push(crate::agent::Choice {
            label: KEEP.into(),
            detail: String::new(),
            steps: Value::Array(Vec::new()),
            picked: false,
        });
        let n = choices.len();
        self.agent.log.push(crate::agent::Entry::Choices {
            title,
            question,
            choices,
            applied: None,
        });
        Ok(ToolResult::json(&json!({
            "offered": n,
            "note": "They're in the chat for the person to pick from; the one they click is made at once. Don't make these changes yourself.",
        })))
    }

    /// Send to the document's machine, by its link.
    fn tool_send_to_machine(&mut self, args: &Value) -> Result<ToolResult, String> {
        if !self.sends_by_window() {
            return self.tool_send_to_skitch();
        }
        let wifi = self.sends_wifi();
        let usb = self.usb_format().is_some();
        self.wlan.open = true;
        let ctx = self.egui_ctx.clone().unwrap_or_default();
        if usb {
            self.wlan.list_drives_now();
        }
        let s = self.wlan.snapshot();
        if let Some(h) = args.get("host").and_then(Value::as_str) {
            if !wifi || s.machine(h).is_none() {
                return Err(format!(
                    "No machine at {h} has answered. machine_status lists the ones found; the person can type an address in Settings › Machines, under the machine's Connections."
                ));
            }
            self.wlan.chosen = Some(h.to_string());
            self.wlan.drive = None;
        } else if let Some(d) = args.get("drive").and_then(Value::as_str) {
            if !usb {
                return Err("This document's machine doesn't receive designs over a USB drive connection.".into());
            }
            let Some(drive) = s
                .drives
                .iter()
                .find(|k| k.name == d || k.path.to_string_lossy() == d)
            else {
                return Err(format!(
                    "No machine on a USB cable shows up as a drive called {d}. machine_status lists the drives (a USB stick isn't one: use export)."
                ));
            };
            self.wlan.drive = Some(drive.path.clone());
            self.wlan.chosen = None;
        } else if self.wlan_dest(&s).is_none() {
            let found = if wifi { s.live().count() } else { 0 };
            let drives = if usb { s.drives.len() } else { 0 };
            match (found, drives) {
                (1, 0) => self.wlan.chosen = s.live().next().map(|f| f.host.clone()),
                (0, 1) => self.wlan.drive = Some(s.drives[0].path.clone()),
                (0, 0) if s.searching.is_some() => {
                    return Err(
                        "Still looking for machines on the network: try again in a few seconds."
                            .into(),
                    );
                }
                (0, 0) => {
                    if wifi && !s.searched {
                        self.wlan.search(&ctx);
                    }
                    return Err(match (wifi, usb) {
                        (true, true) => "No machine found on the network or plugged in by USB cable. Ask the person to turn the machine on and check its Wireless LAN, or to plug it into this computer with its USB cable (the Send to Machine window is open now).",
                        (true, false) => "No machine found on the network yet. Ask the person to turn it on, check its Wireless LAN, or type its address in the Send to Machine window (it's open now).",
                        _ => "No machine is plugged in by its USB cable. Ask the person to plug the machine into this computer with its USB cable and turn it on (the Send to Machine window is open now); for a USB stick, use export instead.",
                    }
                    .into());
                }
                _ => {
                    return Err("There's more than one place to send it: pass `host` or `drive` (machine_status lists them), or ask the person to pick one in the Send to Machine window.".into());
                }
            }
        }
        self.wlan_send_design()?;
        Ok(ToolResult::text(match self.wlan_dest(&self.wlan.snapshot()) {
            Some(crate::wlan::Dest::Drive(_)) => "Writing it to the machine over its USB cable. Call machine_status to see when it's done; the person then opens the design on the machine, and ejects it (Eject in the window) before unplugging the cable.",
            _ => "Sending over Wi-Fi. Call machine_status to see when it's there; the person then picks it on the machine's embroidery screen and sews from the machine.",
        }))
    }

    /// Where the Send to Machine window sends, for agents: the machines on
    /// the network and the USB drives, and the last send.
    pub(crate) fn wlan_json(&self) -> Value {
        let s = self.wlan.snapshot();
        let dest = self.wlan_dest(&s);
        let machines: Vec<Value> = s
            .live()
            .map(|f| {
                let memory = s.memory_of(&f.host).and_then(|m| m.as_ref().ok());
                json!({
                    "host": f.host,
                    "name": f.info.label(),
                    "firmware": f.info.firmware,
                    "field_mm": f.info.field_mm.map(|(w, h)| [w, h]),
                    "free_bytes": memory.map(|m| m.free),
                    "designs_on_it": memory.map(|m| m.files.len()),
                    "chosen": dest == Some(crate::wlan::Dest::Wifi(f.host.clone())),
                    "problem": self.wlan_problem(Some(f)),
                })
            })
            .collect();
        let drives: Vec<Value> = s
            .drives
            .iter()
            .map(|d| {
                json!({
                    "drive": d.name,
                    "path": d.path.to_string_lossy(),
                    "free_bytes": d.free,
                    "chosen": dest == Some(crate::wlan::Dest::Drive(d.path.clone())),
                })
            })
            .collect();
        let last = s.sent.as_ref().map(|x| match &x.result {
            Ok(stored) => json!({ "to": x.label, "file": x.name, "ok": true, "stored_as": stored }),
            Err(e) => json!({ "to": x.label, "file": x.name, "ok": false, "error": e }),
        });
        json!({
            "wifi": self.sends_wifi(),
            "usb_format": self.usb_format(),
            "simulated": self.wlan.simulated(),
            "searching": s.searching.is_some(),
            "machines": machines,
            "drives": drives,
            "sending": s.sending,
            "ejecting": s.ejecting,
            "last_send": last,
        })
    }

    fn tool_send_to_skitch(&mut self) -> Result<ToolResult, String> {
        // (A document set up for a machine that takes a file isn't sent.)
        if !self.sends_direct() {
            return Err(format!(
                "This document is set up for {}, which ZigZag doesn't send to: export a file for it instead (or change the document's machine with set_document).",
                self.ws.machine_label(&self.ed)
                    .or_else(|| self
                        .ws.machines
                        .current
                        .as_deref()
                        .and_then(|id| self.ws.machines.find(id))
                        .map(|p| p.name.clone()))
                    .unwrap_or("a machine".into())
            ));
        }
        let s = self.machine.snapshot();
        self.machine.open = true;
        if s.link != crate::machine::Link::Connected {
            return Err("The Skitch isn't connected. Ask the person to click Connect in the Skitch window (it's open now), then try again.".into());
        }
        let ctx = self.egui_ctx.clone().unwrap_or_default();
        self.try_send_design(&ctx)?;
        Ok(ToolResult::text(
            "Sending. The Skitch window now walks the person through tracing the outline and sewing; call machine_status to follow along.",
        ))
    }

    /// The machine's state for agents.
    pub(crate) fn machine_json(&self) -> Value {
        use zigzag::machine::protocol;
        let s = self.machine.snapshot();
        let ours = self.machine.ours(&s);
        let step = crate::sew::step(&s, ours.is_some());
        let link = match &s.link {
            crate::machine::Link::Off => "not connected".to_string(),
            crate::machine::Link::Searching => "connecting".into(),
            crate::machine::Link::NotFound => "no machine found".into(),
            crate::machine::Link::NotPaired => "not paired with this computer".into(),
            crate::machine::Link::Failed(e) => format!("failed: {e}"),
            crate::machine::Link::Connected => "connected".into(),
            crate::machine::Link::Lost(e) => format!("connection lost: {e}"),
        };
        let error = protocol::error_help(s.error)
            .map(|h| json!({ "code": s.error, "title": h.title, "what_to_do": h.steps }));
        let mut v = json!({
            "connection": link,
            "simulated": s.sim,
            "step": crate::sew::step_name(step),
            "status": s.status.map(|st| st.label()),
            "error": error,
            "model": s.info.as_ref().map(|i| i.model.trim().to_string()),
            "has_our_design": ours.is_some(),
        });
        if let Some(sent) = ours {
            let total = sent.pen.stitches;
            let at = s.progress.map(|p| p.current_stitch as usize).unwrap_or(0);
            let threads: Vec<Value> = sent
                .pen
                .blocks
                .iter()
                .map(|b| {
                    let c = sent
                        .design
                        .blocks
                        .get(b.block)
                        .map(|k| k.color)
                        .unwrap_or([0; 3]);
                    json!({
                        "color": format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]),
                        "stitches": b.end - b.start,
                        "done": at >= b.end,
                    })
                })
                .collect();
            v["progress"] = json!({
                "stitch": at,
                "of": total,
                "thread": sent
                    .pen
                    .thread_at(at, s.status == Some(zigzag::machine::protocol::Status::WaitingForColorChange))
                    .map(|k| k + 1),
                "threads": threads,
            });
        }
        v
    }

    /// `Workspace::resolve` (in `zigzag::editor::tools::agent`), with the window told and answered.
    pub(crate) fn resolve(&self, v: Option<&Value>) -> Result<usize, String> {
        self.tell_ws();
        self.ws.resolve(&self.ed, v)
    }

    /// `Workspace::object_json` (in `zigzag::editor::tools::agent`), with the window told and answered.
    fn object_json(&self, i: usize) -> Value {
        self.tell_ws();
        self.ws.object_json(&self.ed, i)
    }

    /// `Workspace::route_pair` (in `zigzag::editor::tools::agent`), with the window told and answered.
    pub(crate) fn route_pair(&self) -> Option<(usize, usize)> {
        self.tell_ws();
        self.ws.route_pair(&self.ed)
    }

    /// `Workspace::motif_pair` (in `zigzag::editor::tools::agent`), with the window told and answered.
    pub(crate) fn motif_pair(&self) -> Option<(usize, Vec<usize>)> {
        self.tell_ws();
        self.ws.motif_pair(&self.ed)
    }

    /// `Workspace::use_as_motif` (in `zigzag::editor::tools::agent`), with the window told and answered.
    #[cfg(test)]
    pub(crate) fn use_as_motif(&mut self) {
        self.tell_ws();
        self.ws.use_as_motif(&mut self.ed);
        self.after_ws();
    }

    /// `Workspace::route_along_selected` (in `zigzag::editor::tools::agent`), with the window told and answered.
    pub(crate) fn route_along_selected(&mut self) {
        self.tell_ws();
        self.ws.route_along_selected(&mut self.ed);
        self.after_ws();
    }

    /// `Workspace::edit_route_as_path` (in `zigzag::editor::tools::agent`), with the window told and answered.
    pub(crate) fn edit_route_as_path(&mut self) {
        self.tell_ws();
        self.ws.edit_route_as_path(&mut self.ed);
        self.after_ws();
    }

    /// `Workspace::clear_routes` (in `zigzag::editor::tools::agent`), with the window told and answered.
    pub(crate) fn clear_routes(&mut self) {
        self.tell_ws();
        self.ws.clear_routes(&mut self.ed);
        self.after_ws();
    }

    /// `Workspace::design_json` (in `zigzag::editor::tools::agent`), with the window told and answered.
    fn design_json(&self) -> Value {
        self.tell_ws();
        self.ws.design_json(&self.ed)
    }

    /// The agent's reminders name objects for the reader. Comparisons
    /// between versions use stable shape identities instead.
    pub(crate) fn named_problems(&self) -> Vec<crate::agent_turn::Problem> {
        self.ed.issues.iter().map(|i| {
            (i.shape.and_then(|s| self.ed.names.get(s).cloned()), problem_kind(&i.message))
        }).collect()
    }

    pub(crate) fn problems(&self) -> Problems {
        self.tell_ws();
        self.ws.problems(&self.ed)
    }

    /// `Workspace::new_problems` (in `zigzag::editor::tools::agent`), with the window told and answered.
    pub(crate) fn new_problems(&self, before: &Problems) -> Vec<Value> {
        self.tell_ws();
        self.ws.new_problems(&self.ed, before)
    }

    /// `Workspace::replan_soon` (in `zigzag::editor::tools::agent`), with the window told and answered.
    pub(crate) fn replan_soon(&mut self) {
        self.tell_ws();
        self.ws.replan_soon(&mut self.ed);
        self.after_ws();
    }

    /// `Workspace::dirty_needs_plan` (in `zigzag::editor::tools::agent`), with the window told and answered.
    pub(crate) fn dirty_needs_plan(&self) -> bool {
        self.tell_ws();
        self.ws.dirty_needs_plan(&self.ed)
    }

    /// `Workspace::unsew_baseline` (in `zigzag::editor::tools::agent`), with the window told and answered.
    fn unsew_baseline(&mut self, uid: Option<usize>) {
        self.tell_ws();
        self.ws.unsew_baseline(&mut self.ed, uid);
        self.after_ws();
    }

    /// `Workspace::path_for_text` (in `zigzag::editor::tools::agent`), with the window told and answered.
    fn path_for_text(
        &mut self,
        v: Option<&Value>,
    ) -> Result<Option<(usize, zigzag::bezier::BezPath, P)>, String> {
        self.tell_ws();
        let r = self.ws.path_for_text(&mut self.ed, v);
        self.after_ws();
        r
    }

    /// `Workspace::resolve_many` (in `zigzag::editor::tools::agent`), with the window told and answered.
    pub(crate) fn resolve_many(&self, v: Option<&Value>) -> Result<Vec<usize>, String> {
        self.tell_ws();
        self.ws.resolve_many(&self.ed, v)
    }

    /// `Workspace::pinned` (in `zigzag::editor::tools::agent`), with the window told and answered.
    fn pinned(&self, step: &Value) -> Value {
        self.tell_ws();
        self.ws.pinned(&self.ed, step)
    }

    /// `Workspace::sewing_basics` (in `zigzag::editor::tools::agent`), with the window told and answered.
    #[cfg_attr(not(test), allow(dead_code))]
    fn sewing_basics(&self) -> (Vec<Value>, Vec<Value>, Vec<Value>, Option<(f64, usize, usize)>) {
        self.tell_ws();
        self.ws.sewing_basics(&self.ed)
    }

    /// `Workspace::tool_render` (in `zigzag::editor::tools::agent`), with the window told and answered.
    pub(crate) fn tool_render(&mut self, args: &Value) -> Result<ToolResult, String> {
        self.tell_ws();
        let r = self.ws.tool_render(&mut self.ed, args);
        self.after_ws();
        r
    }

    /// `Workspace::fit_view` (in `zigzag::editor::tools::agent`), with the window told and answered.
    pub fn fit_view(&mut self) {
        self.tell_ws();
        self.ws.fit_view();
        self.after_ws();
    }

    /// `Workspace::artwork` (in `zigzag::editor::tools::agent`), with the window told and answered.
    pub(crate) fn artwork(&self) -> Vec<Art> {
        self.tell_ws();
        self.ws.artwork(&self.ed)
    }
}

impl zigzag::editor::tools::agent::Agent for Studio {
    fn parts(&mut self) -> (&mut zigzag::editor::workspace::Workspace, &mut zigzag::editor::Editor) {
        (&mut self.ws, &mut self.ed)
    }

    fn documents(&self) -> (usize, usize) {
        (self.tabs.active, self.tab_count())
    }

    fn refuses(&self, name: &str) -> Option<String> {
        self.agent.caller.refuses(name)
    }

    fn tool_specs(&self) -> &Value {
        cached_tool_specs()
    }

    fn window_tool(&mut self, name: &str, args: &Value) -> Option<Result<ToolResult, String>> {
        // (What the tools asked of the window so far is done first: a
        // window tool may save, or switch to another document.)
        self.after_ws();
        let r = self.window_tool_now(name, args);
        self.tell_ws();
        r
    }
}

impl Studio {
    /// Load a command-line file only after loading the machine list. A
    /// stitch file picks its smallest fitting hoop once, as it opens.
    pub(crate) fn start_headless(&mut self, path: Option<PathBuf>, select: Option<usize>) {
        self.start_with(path.as_slice(), select, false);
        self.prepare_tool_document();
    }

    /// There may be no window frame before the next tool reads the plan.
    fn prepare_tool_document(&mut self) {
        self.follow_app_machine();
        self.apply_limits();
        self.replan_soon();
    }

    /// Run one MCP tool against the live document
    /// (`zigzag::editor::tools::agent::run_tool`), with the window told and
    /// answered.
    pub fn run_tool(&mut self, name: &str, args: &Value) -> ToolResult {
        self.before_tools();
        let r = self.with_review_rollback(name, args, |s| zigzag::editor::tools::agent::run_tool(s, name, args));
        self.after_ws();
        r
    }

    /// Stitch › Fix Issues, and Fix in the Issues list: every issue with a
    /// fix that needs no judgement, fixed by ZigZag itself, no agent asked
    /// (see `Workspace::fix_issues`). One undo step; the status line says
    /// how many, and how many are left.
    pub fn fix_issues_now(&mut self) -> zigzag::editor::tools::fix::FixReport {
        self.before_tools();
        let r = self.ws.fix_issues(&mut self.ed);
        self.after_ws();
        r
    }

    /// Into the object's stitches with these needle points picked: an
    /// issue's place, to put right by hand.
    pub fn edit_stitches_at(&mut self, shape: usize, points: &[zigzag::geom::P]) -> bool {
        self.set_selection(&[shape]);
        self.before_tools();
        self.ws.enter_stitch_edit(&mut self.ed);
        self.after_ws();
        self.before_tools();
        let r = self.ws.pick_stitch_points(&mut self.ed, points);
        self.after_ws();
        r
    }

    /// The fix of one issue (its row's Fix, or the one beside its place on
    /// the canvas): see `Workspace::fix_issue`.
    pub fn fix_issue_now(
        &mut self,
        issue: &zigzag::checks::Issue,
        fix: zigzag::checks::Fix,
    ) -> zigzag::editor::tools::fix::FixReport {
        self.before_tools();
        let r = self.ws.fix_issue_by_person(&mut self.ed, issue, fix);
        self.after_ws();
        r
    }

    /// [`Studio::run_tool`], a panic in it answered as a tool error (see
    /// `zigzag::editor::tools::agent::run_tool_caught`).
    pub fn run_tool_caught(&mut self, name: &str, args: &Value) -> ToolResult {
        self.before_tools();
        let r = self.with_review_rollback(name, args, |s| zigzag::editor::tools::agent::run_tool_caught(s, name, args));
        self.after_ws();
        r
    }

    /// What the tools are told of the window before they run: its facts
    /// (see `tell_ws`), and the person's notes, for render_preview.
    pub(crate) fn before_tools(&mut self) {
        self.ws.note_marks = self.preview_marks();
        self.tell_ws();
    }

    /// The window's own tools: tabs, files, the machine, teaching, the
    /// person's notes, variants and choices. None: not one of them (see
    /// `Workspace::document_tool` for the rest).
    fn window_tool_now(&mut self, name: &str, args: &Value) -> Option<Result<ToolResult, String>> {
        // A preceding non-atomic batch step may have undone the conversion.
        if matches!(name, "set_part" | "make_editable" | "compare_original") {
            self.convert_history();
        }
        Some(match name {
            "reference_shapes" => self.tool_reference_shapes(args),
            "make_picture" => self.tool_make_picture(args),
            "add_text" => {
                let mut spec = zigzag::document::TextSpec::default();
                apply_text_args(&mut spec, args).and_then(|_| {
                    let mut x = args.get("x_mm").and_then(Value::as_f64).unwrap_or(0.0);
                    let mut y = args.get("y_mm").and_then(Value::as_f64).unwrap_or(0.0);
                    let on = self.path_for_text(args.get("on_path"))?;
                    let mut baseline = None;
                    if let Some((src, rel, c)) = on {
                        spec.path = Some(rel);
                        (x, y) = (c.x / 10.0, c.y / 10.0);
                        baseline = Some(self.ed.doc.shapes[src].uid);
                    }
                    let i = self
                        .add_lettering(&spec, (x, y))
                        .map_err(|e| format!("{e:#}"))?;
                    self.unsew_baseline(baseline);
                    self.replan_soon();
                    self.fit_view();
                    Ok(ToolResult::json(&self.object_json(i)))
                })
            }
            "edit_text" => self.resolve(args.get("object")).and_then(|i| {
                let mut spec = self.ed.doc.lettering(i).ok_or(format!(
                    "{} isn't lettering (only text added with add_text can be edited)",
                    self.ed.names[i]
                ))?;
                apply_text_args(&mut spec, args)?;
                let mut baseline = None;
                if args.get("on_path").is_some_and(Value::is_null) {
                    spec.path = None;
                    spec.path_end = None;
                } else if let Some((src, rel, _)) = self.path_for_text(args.get("on_path"))? {
                    spec.path = Some(rel);
                    // (The end it had was along another path.)
                    if args.get("path_end").is_none() {
                        spec.path_end = None;
                    }
                    baseline = Some(self.ed.doc.shapes[src].uid);
                }
                let uid = self.ed.doc.shapes[i].uid;
                self.update_lettering(i, &spec)
                    .map_err(|e| format!("{e:#}"))?;
                self.unsew_baseline(baseline);
                self.replan_soon();
                let i = self
                    .ed.doc
                    .shapes
                    .iter()
                    .position(|s| s.uid == uid)
                    .unwrap_or(i);
                Ok(ToolResult::json(&self.object_json(i)))
            }),
            "open_file" => match args.get("path").and_then(Value::as_str).map(PathBuf::from) {
                Some(p) if p.is_absolute() => {
                    let doc = Document::open(&p).map_err(|e| format!("{e:#}"));
                    doc.map(|d| {
                        let incomplete = d.incomplete;
                        self.open_document(d);
                        self.prepare_tool_document();
                        let mut out = self.design_json();
                        if incomplete {
                            out["warning"] = zigzag::document::INCOMPLETE_FILE.into();
                        }
                        ToolResult::json(&out)
                    })
                }
                _ => Err("path must be absolute".into()),
            },
            "list_documents" => Ok(ToolResult::json(&self.documents_json())),
            "gui_guide" if args.get("topic").and_then(Value::as_str) == Some("screen") => {
                Err("gui_guide's screen topic is called by itself, not as a step of batch or of a choice".into())
            }
            "gui_guide" => {
                // Remote clients get the reference, never live window state.
                let local = !matches!(self.agent.caller, Caller::Remote(_));
                crate::guide::window_guide(args, local.then_some(self)).map(|v| ToolResult::json(&v))
            }
            "teach" => self.tool_teach(args),
            "switch_document" => {
                let infos = self.tab_infos();
                let i = match (
                    args.get("index").and_then(Value::as_u64),
                    args.get("name").and_then(Value::as_str),
                ) {
                    (Some(i), _) => Some(i as usize).filter(|&i| i < infos.len()),
                    (None, Some(n)) => infos.iter().position(|t| t.name == n),
                    _ => return Some(Err(String::from("give index or name"))),
                };
                match i {
                    Some(i) => {
                        self.switch_tab(i);
                        self.prepare_tool_document();
                        Ok(ToolResult::json(&self.documents_json()))
                    }
                    None => Err(format!(
                        "no such document; open: {}",
                        infos
                            .iter()
                            .map(|t| t.name.as_str())
                            .collect::<Vec<_>>()
                            .join(", ")
                    )),
                }
            }
            "new_document" => {
                self.new_tab();
                self.prepare_tool_document();
                Ok(ToolResult::json(&self.documents_json()))
            }
            "get_annotations" => self.tool_get_annotations(),
            "resolve_note" => self.tool_resolve_note(args),
            "make_editable" => self.tool_make_editable(),
            "compare_original" => self.tool_compare_original(args),
            "set_part" => self.tool_set_part(args),
            "start_variants" => self.tool_start_variants(),
            "save_variant" => self.tool_save_variant(args),
            "show_comparison" => self.tool_show_comparison(args),
            "offer_choices" => self.tool_offer_choices(args),
            "ask_teach_or_do" => self.tool_ask_teach_or_do(args),
            "save" => {
                let resolved = match args.get("path").and_then(Value::as_str).map(|p| self.resolve_agent_path(p)) {
                    Some(Err(e)) => return Some(Err(String::from(e))),
                    Some(Ok(r)) => Some(r),
                    None => None,
                };
                if let Some((p, _)) = &resolved
                    && !p.extension().is_some_and(|e| e.eq_ignore_ascii_case("svg"))
                {
                    return Some(Err(String::from(
                        "save writes an SVG: the path must end in .svg (for a machine file, use export)",
                    )));
                }
                if resolved.is_none() && self.ed.doc.path.is_none() {
                    return Some(Err(String::from(
                        "this document has never been saved; pass a path ending in .svg (a file name alone goes in the exports folder)",
                    )));
                }
                let path = match resolved {
                    Some((p, in_exports)) => {
                        if in_exports && let Err(e) = Self::ensure_agent_parent(&p) {
                            return Some(Err(String::from(e)));
                        }
                        Some(p)
                    }
                    None => None,
                };
                // (To its own file is a plain save, which looks first whether
                // something else has changed it. That's asked of the person
                // when they save; an agent is told.)
                let path = path.filter(|p| self.ed.doc.path.as_ref() != Some(p));
                if self.save(path.as_deref()) {
                    Ok(ToolResult::text(self.ws.status.clone()))
                } else if self.tabs.outside.take().is_some() {
                    Err("the file has been changed since it was opened here, so it wasn't saved over; \
                         save to another path, or ask the person to save it in ZigZag, which asks them what to keep"
                        .into())
                } else {
                    Err(self.ws.status.clone())
                }
            }
            "export" if args.get("format").and_then(Value::as_str) == Some("all") => {
                let extras = args.get("extras").and_then(Value::as_bool).unwrap_or(true);
                match args.get("path").and_then(Value::as_str).map(|p| self.agent_path(p)) {
                    Some(Err(e)) => Err(e),
                    Some(Ok(p)) => self
                        .export_all_to(&p, extras)
                        .map(|(n, formats)| {
                            let omitted = zigzag::formats::bundle::omitted(&formats);
                            ToolResult::text(format!(
                                "Wrote {n} files {} {} ({} stitches): {}.{}",
                                if zigzag::formats::bundle::is_zip(&p) { "zipped as" } else { "into" },
                                p.display(),
                                self.ed.design.stitch_count(),
                                formats.join(", "),
                                if omitted.is_empty() {
                                    String::new()
                                } else {
                                    format!(" Skipped {omitted}. See README.txt for format limits.")
                                },
                            ))
                        })
                        .map_err(|e| format!("{e:#}")),
                    None => Err("path is required".into()),
                }
            }
            "export" => {
                // No format: the one the path ends in, or else the one the
                // document's machine reads.
                let resolved = match args.get("path").and_then(Value::as_str).map(|p| self.resolve_agent_path(p)) {
                    Some(Err(e)) => return Some(Err(String::from(e))),
                    Some(Ok(r)) => Some(r),
                    None => None,
                };
                let path = resolved.as_ref().map(|(p, _)| p.clone());
                let in_exports = resolved.as_ref().is_some_and(|(_, e)| *e);
                let named = path
                    .as_ref()
                    .and_then(|p| p.extension())
                    .and_then(|e| e.to_str())
                    .map(str::to_ascii_lowercase)
                    .and_then(|e| {
                        zigzag::machine::profile::machine_format(&e)
                            .or((e == "html").then_some("html"))
                            // (A template is a PDF.)
                            .or((e == "pdf").then_some("template"))
                    });
                let fmt = match args.get("format").and_then(Value::as_str) {
                    Some(f) => Some(f),
                    None => named.or(self.ws.machine(&self.ed).and_then(|p| p.format)),
                };
                let same = |f: &str| {
                    zigzag::machine::profile::machine_format(f).or(["html", "template"].into_iter().find(|h| *h == f))
                };
                match path {
                    // (A machine file under another's name, or over a file
                    // that isn't one, is a mistake either way; and with no
                    // format named, a path that ends in none took the
                    // machine's, so any file at all could be written over.)
                    _ if fmt.is_some_and(|f| named.is_none() || named != same(f)) => {
                        Err(format!(
                            "the path must end in .{}, the format {}",
                            match fmt {
                                Some("template") => "pdf",
                                f => f.unwrap_or(""),
                            },
                            if args.get("format").is_some() {
                                "asked for"
                            } else {
                                "this document's machine reads"
                            }
                        ))
                    }
                    _ if fmt.is_none() => Err(
                        "format is required: the path doesn't end in one (.pes, .dst, …) and the document has no machine that says which file it reads"
                            .into(),
                    ),
                    Some(p) if p.is_absolute() && fmt == Some("template") => {
                        if in_exports
                            && let Err(e) = Self::ensure_agent_parent(&p)
                        {
                            Err(e)
                        } else {
                            self.tool_export_template(args, &p)
                        }
                    }
                    Some(p) if p.is_absolute() => {
                        if in_exports
                            && let Err(e) = Self::ensure_agent_parent(&p)
                        {
                            Err(e)
                        } else {
                            self.export_to(fmt.unwrap_or(""), &p)
                                .and_then(|_| {
                                    let mut said = format!(
                                        "Wrote {} ({} stitches).",
                                        p.display(),
                                        self.ed.design.stitch_count()
                                    );
                                    // The map of its commands to the objects.
                                    if args.get("objects").and_then(Value::as_bool) == Some(true) {
                                        let file = p.file_name().unwrap_or_default().to_string_lossy();
                                        let map = self
                                            .ed.doc
                                            .object_map(&self.ed.design, fmt.unwrap_or(""), &file)
                                            .ok_or_else(|| {
                                                anyhow::anyhow!(
                                                    "the file was written, but only machine files other than pen have an object map"
                                                )
                                            })?;
                                        let to = zigzag::document::Document::object_map_path(&p);
                                        zigzag::safe_write::write(
                                            &to,
                                            serde_json::to_string_pretty(&map)?.as_bytes(),
                                        )?;
                                        said.push_str(&format!(" Wrote {}.", to.display()));
                                    }
                                    Ok(ToolResult::text(said))
                                })
                                .map_err(|e| format!("{e:#}"))
                        }
                    }
                    _ => Err("path is required".into()),
                }
            }
            "export_names" => self.tool_export_names(args),
            "export_sizes" => self.tool_export_sizes(args),
            "send_to_skitch" => self.tool_send_to_skitch(),
            "send_to_machine" => self.tool_send_to_machine(args),
            "machine_status" => Ok(ToolResult::json(
                &if self.sends_by_window() {
                    self.wlan_json()
                } else {
                    self.machine_json()
                },
            )),
            // Lets tests prove a panic in a tool is an error, not a crash —
            // and that what it changed first is put back.
            #[cfg(test)]
            "__panic__" => {
                if args.get("mutate").and_then(Value::as_bool) == Some(true) {
                    self.ed.modified = true;
                    self.ed.selected = Some(usize::MAX);
                    self.ed.undo.push(self.ed.doc.clone());
                    self.ed.redo.push(self.ed.doc.clone());
                    self.ed.doc.name = "panicked".into();
                }
                if args.get("switch_tab").and_then(Value::as_bool) == Some(true) {
                    self.new_tab();
                }
                panic!("test-only panic");
            }
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    #[allow(unused_imports)]
    use crate::app::{HOOPS, SPM, Studio, shape_bounds};
    #[allow(unused_imports)]
    use crate::mcp::{Content, ToolResult};
    #[allow(unused_imports)]
    use crate::widgets::{allowed_kinds, kind_name};
    #[allow(unused_imports)]
    use serde_json::{Value, json};
    #[allow(unused_imports)]
    use std::path::PathBuf;
    #[allow(unused_imports)]
    use zigzag::checks::{Issue, Level};
    #[allow(unused_imports)]
    use zigzag::document::{Document, Placement};
    #[allow(unused_imports)]
    use zigzag::formats::preview::{Art, PreviewOptions, render_png};
    #[allow(unused_imports)]
    use zigzag::geom::{Bounds, P};
    #[allow(unused_imports)]
    use zigzag::params::{FABRICS, Kind, Params, fill_underlay, parse_hex, underlay};
    #[allow(unused_imports)]
    use zigzag::svg::{Geometry, Part};
    use super::*;

    /// A design with an issue of each kind Fix Issues fixes by itself.
    fn fixable() -> Studio {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="-50 -50 100 100">
            <rect id="narrow_fill" x="-40" y="-30" width="2" height="30" fill="#336699"/>
            <rect id="speck_fill" x="-20" y="-30" width="1" height="1" fill="#993333"/>
            <path id="wide_satin" d="M0,10 L30,10" stroke="#000000" stroke-width="10" fill="none"/>
            <rect id="edge_fill" x="35" y="25" width="20" height="10" fill="#448844"/>
        </svg>"##;
        let mut s = Studio::with_file(None, None);
        s.set_document(Document::from_svg(svg, "fixable", None).unwrap());
        // (Satins split long stitches unless told not to.)
        ok(s.run_tool("set_object", &json!({ "object": 2, "split_mm": 0 })));
        // (Over the hoop's right edge, though it would fit.)
        ok(s.run_tool("transform_objects", &json!({ "objects": [0, 1, 2, 3], "move_by_mm": [20, 0] })));
        s.plan_now();
        s
    }

    fn kinds(s: &Studio) -> Vec<Option<Kind>> {
        s.ed.doc.shapes.iter().map(|x| x.params.kind).collect()
    }

    #[test]
    fn fix_issues_fixes_what_needs_no_judgement_in_one_undo_step() {
        let mut s = fixable();
        let said = |s: &Studio, what: &str| s.ed.issues.iter().any(|i| i.message.starts_with(what));
        for what in ["Narrow for a fill", "Too small to fill", "Stitches too long: this satin", "Outside the hoop's sewing field where it sits"] {
            assert!(said(&s, what), "{what}: {:?}", s.ed.issues);
        }
        assert!(s.ws.has_fixes(&s.ed));
        assert!(s.action_enabled(crate::commands::Action::FixIssues));
        let before = (s.ed.doc.to_svg().unwrap(), kinds(&s), s.ed.undo.len());
        let r = s.fix_issues_now();
        assert_eq!(r.made.len(), 4, "{:?}", r.made);
        assert_eq!(s.ed.undo.len(), before.2 + 1, "one undo step");
        let k = kinds(&s);
        assert_eq!(k[0], Some(Kind::Satin), "the narrow fill in satin");
        assert_eq!(k[1], Some(Kind::Run), "the speck in run");
        assert_eq!(s.ed.doc.shapes[2].params.satin_split(), Some(7.0));
        // In the hoop, and nothing left of what was fixed.
        let b = s.ed.design.bounds();
        assert!(b.min.x >= -500.0 && b.max.x <= 500.0 && b.min.y >= -500.0 && b.max.y <= 500.0, "{b:?}");
        for what in ["Narrow for a fill", "Too small to fill", "Stitches too long: this satin", "Outside the hoop's sewing field where it sits"] {
            assert!(!said(&s, what), "{what}: {:?}", s.ed.issues);
        }
        assert!(s.ws.status.starts_with("Fixed 4 issues"), "{}", s.ws.status);
        // One undo takes it all back.
        assert!(s.ws.apply_history(&mut s.ed, zigzag::editor::History::Undo));
        s.plan_now();
        assert_eq!(kinds(&s), before.1);
        assert_eq!(s.ed.doc.to_svg().unwrap(), before.0);
        // Nothing to fix: nothing changes, no undo step.
        let mut clean = Studio::with_file(None, None);
        clean.set_document(Document::from_svg(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="-50 -50 100 100"><circle id="fill" cx="0" cy="0" r="15" fill="#336699"/></svg>"##,
            "clean",
            None,
        ).unwrap());
        clean.plan_now();
        let n = clean.ed.undo.len();
        assert!(clean.fix_issues_now().made.is_empty());
        assert_eq!(clean.ed.undo.len(), n);
    }

    /// Each issue offers its ways of fixing it, the one Fix Issues makes
    /// first, and the one chosen is made: alone, and the issue goes.
    #[test]
    fn an_issue_is_fixed_the_way_thats_chosen() {
        use zigzag::checks::Fix;
        let find = |s: &Studio, what: &str| s.ed.issues.iter().find(|i| i.message.starts_with(what)).cloned();
        let options = |s: &Studio, what: &str| -> Vec<Fix> {
            let i = find(s, what).unwrap_or_else(|| panic!("{what}: {:?}", s.ed.issues));
            s.ws.fix_options(&s.ed, &i).into_iter().map(|f| f.0).collect()
        };
        // The speck: Run, bigger, or out of the design.
        let mut s = fixable();
        let small = options(&s, "Too small to fill");
        assert_eq!(small[0], Fix::Kind(Kind::Run));
        assert!(matches!(small[1], Fix::Scale(p) if p > 100), "{small:?}");
        assert_eq!(small[2], Fix::Remove);
        // Made bigger: a fill still, and big enough; nothing else touched.
        let (issue, before) = (find(&s, "Too small to fill").unwrap(), kinds(&s));
        let undo = s.ed.undo.len();
        let r = s.fix_issue_now(&issue, small[1]);
        assert_eq!(r.made.len(), 1, "{:?}", r.made);
        assert!(find(&s, "Too small to fill").is_none(), "{:?}", s.ed.issues);
        assert_eq!((kinds(&s), s.ed.undo.len()), (before, undo + 1));
        assert!(find(&s, "Narrow for a fill").is_some(), "the others are left");
        // Or removed: one object fewer.
        let mut s = fixable();
        let (issue, n) = (find(&s, "Too small to fill").unwrap(), s.ed.doc.shapes.len());
        s.fix_issue_now(&issue, Fix::Remove);
        assert_eq!(s.ed.doc.shapes.len(), n - 1);
        assert!(find(&s, "Too small to fill").is_none());
        // A satin too wide: split (a stroke's can't be filled instead, so
        // that isn't offered).
        let s = fixable();
        assert_eq!(options(&s, "Stitches too long: this satin"), vec![Fix::AutoSplit]);
    }

    /// A satin too thin is widened: a line by its width, a shape by its
    /// outline grown, each till the checks pass it. One undo step.
    #[test]
    fn a_thin_satin_is_widened() {
        use zigzag::checks::Fix;
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="-50 -50 100 100">
            <path id="line" d="M -30 -20 L 30 -20" fill="none" stroke="#336699" stroke-width="0.6"/>
            <rect id="bar" x="-30" y="10" width="60" height="0.7" fill="#993333"/></svg>"##;
        let mut s = Studio::with_file(None, None);
        s.set_document(Document::from_svg(svg, "thin", None).unwrap());
        for name in ["line", "bar"] {
            ok(s.run_tool("set_object", &json!({ "object": name, "kind": "satin" })));
        }
        s.plan_now();
        for name in ["line", "bar"] {
            let i = s.ed.names.iter().position(|n| n == name).unwrap();
            let issue = s
                .ed
                .issues
                .iter()
                .find(|x| x.shape == Some(i) && x.message.contains("atin"))
                .cloned()
                .unwrap_or_else(|| panic!("{name}: {:?}", s.ed.issues));
            let options = s.ws.fix_options(&s.ed, &issue);
            let widen = options
                .iter()
                .find(|f| matches!(f.0, Fix::Widen(_)))
                .unwrap_or_else(|| panic!("{name}: {} -> {options:?}", issue.message))
                .0;
            let undo = s.ed.undo.len();
            let r = s.fix_issue_now(&issue, widen);
            assert_eq!(r.made.len(), 1, "{name}: {}", s.ws.status);
            assert_eq!(s.ed.undo.len(), undo + 1);
            let i = s.ed.names.iter().position(|n| n == name).unwrap();
            assert!(
                !s.ed.issues.iter().any(|x| x.shape == Some(i) && x.message == issue.message),
                "{name}: {:?}",
                s.ed.issues
            );
            assert_eq!(s.ed.doc.shapes[i].params.kind, Some(Kind::Satin), "still a satin");
        }
    }

    #[test]
    fn fix_issues_turns_a_design_that_fits_the_hoop_turned() {
        // 120 × 60 mm in a 100 × 140 hoop: too wide, fits turned.
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="200mm" height="200mm" viewBox="-100 -100 200 200">
            <rect id="fill" x="-60" y="-30" width="120" height="60" fill="#336699"/></svg>"##;
        let mut s = Studio::with_file(None, None);
        let mut doc = Document::from_svg(svg, "wide", None).unwrap();
        doc.settings.hoop = (100.0, 140.0);
        s.set_document(doc);
        s.plan_now();
        assert!(s.ed.issues.iter().any(|i| i.level == Level::Error && i.message.contains("Turned a quarter turn")), "{:?}", s.ed.issues);
        let r = s.fix_issues_now();
        assert!(r.made.iter().any(|m| m.contains("turned")), "{:?}", r.made);
        let b = s.ed.design.bounds();
        assert!(b.width() < b.height(), "turned: {b:?}");
        assert!(!s.ed.issues.iter().any(|i| i.level == Level::Error), "{:?}", s.ed.issues);
        assert_eq!(s.ed.undo.len(), 1);
    }

    #[test]
    fn fix_issues_leaves_lettering_and_hand_edited_stitches_alone() {
        // Thin satin lettering: its fix is the person's (taller, heavier).
        let mut s = Studio::with_file(None, None);
        ok(s.run_tool("add_text", &json!({ "text": "Script", "font": "Sacramento", "size_mm": 5.0 })));
        s.plan_now();
        let before = kinds(&s);
        s.fix_issues_now();
        assert_eq!(kinds(&s), before, "lettering never set in Run");
        // An object whose stitches were moved by hand keeps them.
        let mut s = fixable();
        s.ed.doc.shapes[1].stitches = zigzag::edited::Stitches::new(&[vec![P::new(0.0, 0.0), P::new(10.0, 0.0), P::new(10.0, 5.0)]]);
        let r = s.fix_issues_now();
        assert!(r.made.iter().all(|m| !m.starts_with(&s.ed.names[1])), "{:?}", r.made);
    }

    #[test]
    fn agents_fix_issues_and_hear_whats_left() {
        let mut s = fixable();
        let v = ok(s.run_tool("fix_issues", &json!({})));
        assert_eq!(v["fixed"].as_array().unwrap().len(), 4, "{v}");
        assert!(v["left"].is_array(), "{v}");
        // Again: nothing more it can fix.
        let v = ok(s.run_tool("fix_issues", &json!({})));
        assert_eq!(v["fixed"].as_array().unwrap().len(), 0, "{v}");
    }

    #[test]
    fn a_terse_steps_one_added_object_is_named_by_dollar_name() {
        // (A terse step lists what it added by name alone; `made` too.)
        let terse = [json!({ "ok": true, "added": ["leaf"] })];
        assert_eq!(resolve_refs(&json!("$0.name"), &terse).unwrap(), "leaf");
        let made = [json!({ "ok": true, "made": [{ "name": "stem" }] })];
        assert_eq!(resolve_refs(&json!("$0.name"), &made).unwrap(), "stem");
        // And the hint for a miss names a reference that works.
        let two = [json!({ "ok": true, "added": ["a", "b"] })];
        let e = resolve_refs(&json!("$0.name"), &two).unwrap_err();
        assert!(e.contains("\"$0.added.0\"") && !e.contains("added.0.name"), "{e}");
    }

    #[test]
    fn a_missing_name_lists_a_dozen_objects_not_hundreds() {
        let few: Vec<String> = ["Face", "Mouth"].map(String::from).to_vec();
        assert_eq!(no_object_named("Hat", &few), "no object named 'Hat'. Objects: Face, Mouth");
        let many: Vec<String> = (0..80).map(|i| format!("trace {i}")).collect();
        let why = no_object_named("Illustrated blue ground", &many);
        assert!(why.contains("trace 11, and 68 more (get_design lists them all)"), "{why}");
        assert!(!why.contains("trace 12"), "{why}");
    }
    use std::io::{Read, Write};

    const BADGE: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">
        <circle id="patch" cx="50" cy="50" r="48" fill="#1d3557"/>
        <path id="ring" d="M50,8 a42,42 0 1,0 0.01,0 Z M50,14 a36,36 0 1,0 0.01,0 Z" fill="#f1faee" fill-rule="evenodd"/>
        <rect id="bar" x="20" y="46" width="60" height="8" fill="#e63946"/>
        <path id="stitchline" d="M25,70 L75,70" stroke="#f1faee" stroke-width="1" fill="none"/>
    </svg>"##;

    fn text(r: &ToolResult) -> String {
        r.content
            .iter()
            .filter_map(|c| match c {
                Content::Text(t) => Some(t.clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn ok(r: ToolResult) -> Value {
        assert!(!r.is_error, "tool failed: {}", text(&r));
        serde_json::from_str(&text(&r)).unwrap_or(Value::Null)
    }

    /// Two 20 mm squares of one color: "a" on the left and "b" on the right, 30 mm apart.
    const TWO: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="50mm" viewBox="0 0 100 50">
        <rect id="a" x="0" y="15" width="20" height="20" fill="#336699"/>
        <rect id="b" x="50" y="15" width="20" height="20" fill="#336699"/>
    </svg>"##;

    fn studio_with(svg: &str) -> Studio {
        let mut s = Studio::with_file(None, None);
        s.set_document(zigzag::document::Document::from_svg(svg, "t", None).unwrap());
        s.replan();
        s
    }

    #[test]
    fn set_object_end_mm_snaps_to_the_outline() {
        let mut s = studio_with(TWO);
        let at = |s: &Studio, n: &str| s.ed.names.iter().position(|x| x == n).unwrap();
        // A point off the outline of "a": kept as the outline point nearest it.
        let r = s.run_tool("set_object", &json!({ "object": "a", "end_mm": [-12.0, 0.0] }));
        assert!(!r.is_error, "{r:?}");
        let sh = &s.ed.doc.shapes[at(&s, "a")];
        assert_eq!(sh.params.end, zigzag::design::outline_param(&sh.geometry, P::new(-120.0, 0.0)));
        let v = ok(s.run_tool("get_design", &json!({})));
        assert!(v["objects"][at(&s, "a")]["end_mm"].is_array());
        let r = s.run_tool("set_object", &json!({ "object": "a", "end_mm": null }));
        assert!(!r.is_error);
        assert_eq!(s.ed.doc.shapes[at(&s, "a")].params.end, None);
    }

    #[test]
    fn place_file_adds_a_machine_file_as_one_group_named_for_it() {
        use zigzag::design::{Block, Design, Run};
        let run = |pts: &[(f64, f64)]| Run {
            pts: pts.iter().map(|&(x, y)| P::new(x, y)).collect(),
            trim_before: true,
        };
        let star = Design {
            name: "star".into(),
            blocks: vec![
                Block {
                    color: [255, 200, 0],
                    runs: vec![run(&[(-100.0, 0.0), (0.0, -60.0), (100.0, 0.0)])],
                },
                Block {
                    color: [20, 50, 190],
                    runs: vec![run(&[(-100.0, 60.0), (100.0, 60.0)])],
                },
            ],
            ..Design::default()
        };
        let dir = std::env::temp_dir().join(format!("zigzag-place-tool-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Red Cross Star.dst");
        std::fs::write(&path, zigzag::formats::dst::write_dst(&star)).unwrap();

        let mut s = Studio::with_file(None, None);
        ok(s.run_tool("add_svg", &json!({ "svg": BADGE, "replace": true })));
        let n = s.ed.doc.shapes.len();
        let undo = s.ed.undo.len();
        let r = ok(s.run_tool(
            "place_file",
            &json!({ "path": path.to_str().unwrap(), "x_mm": 10.0, "y_mm": 5.0 }),
        ));
        assert_eq!(r["added"].as_array().unwrap().len(), 2, "{r}");
        assert_eq!(r["group"], "Red Cross Star", "the file's whole name: {r}");
        assert_eq!(r["width_mm"], 20.0, "kept its size: {r}");
        assert_eq!(r["height_mm"], 12.0, "{r}");
        assert_eq!(r["fits_hoop"], true);
        assert_eq!(s.ed.doc.shapes.len(), n + 2, "what was there stays");
        assert_eq!(s.ed.undo.len(), undo + 1, "one undo step");
        for o in r["added"].as_array().unwrap() {
            assert_eq!(o["kind"], "manual", "{o}");
        }
        // A relative path or a missing file is an error that changes nothing.
        assert!(
            s.run_tool("place_file", &json!({ "path": "star.dst" }))
                .is_error
        );
        assert!(
            s.run_tool(
                "place_file",
                &json!({ "path": dir.join("missing.pes").to_str().unwrap() }),
            )
            .is_error
        );
        assert_eq!(s.ed.doc.shapes.len(), n + 2);
        s.run_tool("undo", &json!({}));
        assert_eq!(s.ed.doc.shapes.len(), n, "undo takes it out");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tool_list_is_well_formed() {
        let tools = tool_specs();
        let names: Vec<&str> = tools
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect();
        for want in [
            "get_design",
            "list_machines",
            "add_svg",
            "set_object",
            "render_preview",
            "check_design",
            "save",
            "export",
            "undo",
        ] {
            assert!(names.contains(&want), "{want} missing");
        }
        for t in tools.as_array().unwrap() {
            assert_eq!(t["inputSchema"]["type"], "object", "{}", t["name"]);
            assert!(t["description"].as_str().unwrap().len() > 10);
        }
    }

    #[test]
    fn a_save_that_fails_says_so_even_with_nothing_unsaved() {
        let mut s = Studio::with_file(None, None);
        ok(s.run_tool("add_svg", &json!({ "svg": BADGE, "replace": true })));
        s.ed.modified = false;
        let nowhere = std::env::temp_dir()
            .join(format!("zz-no-such-dir-{}", std::process::id()))
            .join("a.svg");
        let r = s.run_tool("save", &json!({ "path": nowhere }));
        assert!(r.is_error, "{}", text(&r));
    }

    #[test]
    fn text_on_a_path_undoes_with_its_path_sewn_again() {
        let mut s = Studio::with_file(None, None);
        ok(s.run_tool("add_svg", &json!({ "svg": BADGE, "replace": true })));
        let kind = |s: &Studio| {
            let i = s.ed.names.iter().position(|n| n == "stitchline").unwrap();
            s.ed.doc.shapes[i].params.kind
        };
        let before = kind(&s);
        // Text that can't be made leaves the path as it was.
        let r = s.run_tool("add_text", &json!({ "text": " ", "on_path": "stitchline" }));
        assert!(r.is_error);
        assert_eq!(kind(&s), before);
        ok(s.run_tool(
            "add_text",
            &json!({ "text": "Hi", "on_path": "stitchline" }),
        ));
        assert_eq!(kind(&s), Some(Kind::Skip));
        s.run_tool("undo", &json!({}));
        assert_eq!(kind(&s), before, "one step: the text and its path");
    }

    #[test]
    fn get_design_says_what_is_selected() {
        let mut s = Studio::with_file(None, None);
        ok(s.run_tool("add_svg", &json!({ "svg": BADGE, "replace": true })));
        ok(s.run_tool("select", &json!({ "object": "bar" })));
        let d = ok(s.run_tool("get_design", &json!({})));
        assert_eq!(d["document"]["selected"], json!(["bar"]));
    }

    #[test]
    fn objects_are_lined_up_combined_renamed_and_changed_together() {
        let mut s = Studio::with_file(None, None);
        ok(s.run_tool(
            "add_svg",
            &json!({ "svg": BADGE, "width_mm": 50.0, "replace": true }),
        ));
        let center = |s: &mut Studio, name: &str| {
            let d = ok(s.run_tool("get_design", &json!({})));
            let o = d["objects"]
                .as_array()
                .unwrap()
                .iter()
                .find(|o| o["name"] == name)
                .unwrap_or_else(|| panic!("no {name} in {d}"))
                .clone();
            (
                o["center_mm"][0].as_f64().unwrap(),
                o["center_mm"][1].as_f64().unwrap(),
            )
        };
        // Off to one side, then back to the middle of the hoop.
        ok(s.run_tool(
            "transform_objects",
            &json!({ "objects": "bar", "move_by_mm": [7, 3] }),
        ));
        ok(s.run_tool(
            "align_objects",
            &json!({ "objects": "bar", "align": "center", "to": "hoop" }),
        ));
        ok(s.run_tool(
            "align_objects",
            &json!({ "objects": "bar", "align": "middle", "to": "hoop" }),
        ));
        let (x, y) = center(&mut s, "bar");
        assert!(x.abs() < 0.05 && y.abs() < 0.05, "{x}, {y}");
        // Several changed the same way, as one undo step.
        let undo = s.ed.undo.len();
        let r = s.run_tool(
            "set_object",
            &json!({ "objects": ["patch", "bar"], "color": "#112233" }),
        );
        assert!(!r.is_error, "{}", text(&r));
        assert_eq!(s.ed.undo.len(), undo + 1);
        for n in ["patch", "bar"] {
            let i = s.ed.names.iter().position(|x| x == n).unwrap();
            assert_eq!(s.ed.doc.shapes[i].color, [0x11, 0x22, 0x33]);
        }
        ok(s.run_tool(
            "rename_object",
            &json!({ "object": "bar", "name": "banner" }),
        ));
        assert!(s.ed.names.iter().any(|n| n == "banner"), "{:?}", s.ed.names);
        // Undone and done again.
        s.run_tool("undo", &json!({}));
        assert!(s.ed.names.iter().any(|n| n == "bar"));
        assert_eq!(text(&s.run_tool("redo", &json!({}))), "Redone.");
        assert!(s.ed.names.iter().any(|n| n == "banner"));
        // Two shapes made one.
        let n = s.ed.doc.shapes.len();
        let r = ok(s.run_tool("combine_shapes", &json!({ "objects": ["patch", "banner"] })));
        assert_eq!(r["added"].as_array().unwrap().len(), 1);
        assert_eq!(s.ed.doc.shapes.len(), n - 1);
        // Part of a name doesn't delete; several named in full do.
        assert!(
            s.run_tool("delete_object", &json!({ "object": "stitch" }))
                .is_error
        );
        let r = s.run_tool(
            "delete_object",
            &json!({ "objects": ["ring", "stitchline"] }),
        );
        assert!(!r.is_error, "{}", text(&r));
        assert_eq!(s.ed.doc.shapes.len(), n - 3);
    }

    #[test]
    fn a_closer_look_and_what_a_short_answer_keeps() {
        let mut s = Studio::with_file(None, None);
        ok(s.run_tool(
            "add_svg",
            &json!({ "svg": BADGE, "width_mm": 50.0, "replace": true }),
        ));
        // A reading tool's answer is never the short one.
        assert!(only_reads("get_path") && only_reads("measure_stitching"));
        // A wide-open stitch keeps its spacing; an end at 1 is the far end.
        ok(s.run_tool(
            "set_object",
            &json!({ "object": "patch", "kind": "meander", "spacing_mm": 3 }),
        ));
        let i = s.ed.names.iter().position(|x| x == "patch").unwrap();
        assert_eq!(s.ed.doc.shapes[i].params.spacing, Some(3.0));
        ok(s.run_tool("set_object", &json!({ "object": "stitchline", "end": 1 })));
        let i = s.ed.names.iter().position(|x| x == "stitchline").unwrap();
        assert!(s.ed.doc.shapes[i].params.end.unwrap() > 0.99);
        // A file under another format's name isn't written.
        let to = std::env::temp_dir().join(format!("zz-{}.dst", std::process::id()));
        assert!(
            s.run_tool("export", &json!({ "format": "pes", "path": to }))
                .is_error
        );
        assert!(!to.exists());
        // A line has no height to resize.
        assert!(
            s.run_tool(
                "transform_objects",
                &json!({ "objects": "stitchline", "height_mm": 2 })
            )
            .is_error
        );
        // And a turn too far is only an angle.
        ok(s.run_tool("set_object", &json!({ "object": "bar", "angle": 1e300 })));
    }

    #[test]
    fn preview_thread_width_only_changes_the_picture() {
        let mut s = Studio::with_file(None, None);
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="20mm" height="10mm" viewBox="0 0 20 10">
            <path id="rows_manual" d="M1 2H19 M1 3H19 M1 4H19 M1 5H19 M1 6H19" stroke="#002088" fill="none"/>
        </svg>"##;
        ok(s.run_tool("add_svg", &json!({"svg":svg,"replace":true})));
        let render = |s: &mut Studio, args: Value| {
            let r = s.run_tool("render_preview", &args);
            assert!(!r.is_error, "{}", text(&r));
            r.content.iter().find_map(|v| match v {
                Content::Image(bytes) => Some(bytes.clone()),
                _ => None,
            }).unwrap()
        };
        let coords = |s: &Studio| s.ed.design.blocks.iter().map(|b| {
            (b.color, b.runs.iter().map(|r| r.pts.clone()).collect::<Vec<_>>())
        }).collect::<Vec<_>>();
        let initial = render(&mut s, json!({}));
        let before = coords(&s);
        assert!(!before.is_empty());
        let dst = zigzag::formats::dst::write_dst(&s.ed.design);
        assert_eq!(initial, render(&mut s, json!({"thread_mm":0.40})));
        let wide = render(&mut s, json!({"thread_mm":0.75}));
        let covered = |bytes: &[u8]| resvg::tiny_skia::Pixmap::decode_png(bytes).unwrap()
            .pixels().iter().filter(|p| p.red() < 50 && p.blue() > 90).count();
        assert!(covered(&wide) > covered(&initial));
        assert_eq!(initial, render(&mut s, json!({})));
        s.prefs.preview_thread_mm = 0.75;
        assert_eq!(wide, render(&mut s, json!({})));
        assert_eq!(initial, render(&mut s, json!({"thread_mm":0.40})));
        assert_eq!(s.prefs.preview_thread_mm, 0.75);
        assert_eq!(render(&mut s, json!({"artwork":true,"thread_mm":0.05})),
                   render(&mut s, json!({"artwork":true,"thread_mm":2.0})));
        for w in [json!(0), json!(-1), json!(0.049), json!(2.001), json!("0.4"), json!(null)] {
            assert!(s.run_tool("render_preview", &json!({"thread_mm":w})).is_error);
        }
        assert_eq!(coords(&s), before);
        assert_eq!(zigzag::formats::dst::write_dst(&s.ed.design), dst);
    }

    #[test]
    fn render_preview_zooms_in_and_shows_the_artwork() {
        let mut s = Studio::with_file(None, None);
        // A blue square on the left, a small red dot well off to the right.
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="80mm" height="20mm" viewBox="0 0 80 20">
            <rect id="square" x="0" y="0" width="20" height="20" fill="#0000ff"/>
            <circle id="dot" cx="70" cy="10" r="3" fill="#ff0000"/></svg>"##;
        ok(s.run_tool("add_svg", &json!({ "svg": svg, "replace": true })));
        let dot = ok(s.run_tool("get_design", &json!({})))["objects"][1]["center_mm"].clone();
        let (dx, dy) = (dot[0].as_f64().unwrap(), dot[1].as_f64().unwrap());
        let pixels = |r: &ToolResult| {
            assert!(!r.is_error, "{}", text(r));
            let png = r
                .content
                .iter()
                .find_map(|c| match c {
                    Content::Image(b) => Some(b.clone()),
                    _ => None,
                })
                .unwrap();
            resvg::tiny_skia::Pixmap::decode_png(&png).unwrap()
        };
        let center = |p: &resvg::tiny_skia::Pixmap| {
            let c = p.pixel(p.width() / 2, p.height() / 2).unwrap();
            [c.red(), c.green(), c.blue()]
        };
        let blue = |p: &resvg::tiny_skia::Pixmap| {
            p.pixels()
                .iter()
                .filter(|c| c.blue() > 200 && c.red() < 60)
                .count()
        };

        // The artwork, close up on the dot: solid red in the middle, and
        // the square nowhere in the frame.
        let r = s.run_tool(
            "render_preview",
            &json!({ "artwork": true, "object": "dot" }),
        );
        let img = pixels(&r);
        assert_eq!(center(&img), [255, 0, 0]);
        assert_eq!(blue(&img), 0);
        assert!(text(&r).contains("artwork as drawn") && text(&r).contains("Close-up"));

        // The stitches in a region around the dot: no square either, and
        // the frame is that region's shape (twice as wide as high).
        let r = s.run_tool(
            "render_preview",
            &json!({ "region": { "x_mm": dx, "y_mm": dy, "width_mm": 16, "height_mm": 8 }, "width_px": 400 }),
        );
        let img = pixels(&r);
        assert_eq!(blue(&img), 0);
        assert_eq!((img.width(), img.height()), (400, 200));

        // The whole artwork has both.
        let img = pixels(&s.run_tool("render_preview", &json!({ "artwork": true })));
        assert!(blue(&img) > 0);

        // Mistakes are said.
        for bad in [
            json!({ "object": "dot", "region": { "x_mm": 0, "y_mm": 0, "width_mm": 5, "height_mm": 5 } }),
            json!({ "region": { "x_mm": 0, "y_mm": 0, "width_mm": 0.1, "height_mm": 5 } }),
            json!({ "region": { "x_mm": 0, "y_mm": 0 } }),
            json!({ "artwork": "yes" }),
        ] {
            assert!(s.run_tool("render_preview", &bad).is_error, "{bad}");
        }
    }

    #[test]
    fn choices_that_cant_go_together_arent_offered_as_all() {
        let c = |steps: Value| crate::agent::Choice {
            label: "x".into(),
            detail: String::new(),
            steps,
            picked: false,
        };
        let set = |o: &str, k: &str| json!({ "tool": "set_object", "arguments": { "object": o, "kind": k } });
        // Two settings of different objects go together.
        assert!(combinable(&[
            c(json!([set("a", "satin")])),
            c(json!([set("b", "run")]))
        ]));
        // One deletes what the other changes.
        let del = json!({ "tool": "delete_object", "arguments": { "object": "a" } });
        assert!(!combinable(&[c(json!([del])), c(json!([set("a", "run")]))]));
        // One counts its steps from its own first.
        let dup = json!({ "tool": "duplicate_objects", "arguments": { "objects": "b" } });
        let moved = json!({ "tool": "transform_objects", "arguments": { "objects": "$0.added.0.name", "scale": 2 } });
        assert!(!combinable(&[
            c(json!([set("a", "satin")])),
            c(json!([dup, moved]))
        ]));
    }

    #[test]
    fn a_choice_is_checked_when_its_offered_and_names_its_objects() {
        let mut s = Studio::with_file(None, None);
        ok(s.run_tool("add_svg", &json!({ "svg": BADGE, "replace": true })));
        let offer = |s: &mut Studio, steps: Value| {
            s.run_tool(
                "offer_choices",
                &json!({ "title": "t", "question": "q", "choices": [{ "label": "a", "steps": steps }] }),
            )
        };
        // A misspelt argument, or an object that isn't there, is said now.
        assert!(
            offer(
                &mut s,
                json!([{ "tool": "set_object", "arguments": { "object": "bar", "knd": "run" } }])
            )
            .is_error
        );
        assert!(offer(&mut s, json!([{ "tool": "set_object", "arguments": { "object": "nothing", "kind": "run" } }])).is_error);
        // By its place in the sewing order: kept by name.
        let i = s.ed.names.iter().position(|n| n == "bar").unwrap();
        let r = offer(
            &mut s,
            json!([{ "tool": "set_object", "arguments": { "object": i, "kind": "run" } }]),
        );
        assert!(!r.is_error, "{}", text(&r));
        let kept = s.agent.log.iter().rev().find_map(|e| match e {
            crate::agent::Entry::Choices { choices, .. } => Some(choices[0].steps.clone()),
            _ => None,
        });
        assert_eq!(kept.unwrap()[0]["arguments"]["object"], "bar");
    }

    #[test]
    fn get_design_says_each_prompt_once() {
        let mut s = Studio::with_file(None, None);
        ok(s.run_tool("add_svg", &json!({ "svg": BADGE, "replace": true })));
        let all: Vec<usize> = (0..s.ed.doc.shapes.len()).collect();
        s.ed.doc.set_prompt(&all, "a badge").unwrap();
        let d = ok(s.run_tool("get_design", &json!({})));
        assert_eq!(d["prompts"], json!(["a badge"]));
        assert!(
            d["objects"]
                .as_array()
                .unwrap()
                .iter()
                .all(|o| o["prompt"] == 0),
            "{d}"
        );
    }

    #[test]
    fn trim_before_schema_set_get_and_reset() {
        let specs = tool_specs();
        let spec = specs
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["name"] == "set_object")
            .unwrap();
        assert_eq!(
            spec["inputSchema"]["properties"]["trim_before"]["type"],
            json!(["boolean", "null"])
        );
        let mut s = Studio::with_file(None, None);
        ok(s.run_tool("add_svg", &json!({"svg": BADGE, "replace": true})));
        for on in [json!(true), json!(false), Value::Null] {
            let expected = if on == json!(false) { Value::Null } else { on.clone() };
            let r = ok(s.run_tool("set_object", &json!({"object": "bar", "trim_before": on})));
            assert_eq!(r["settings"]["trim_before"], expected);
            let r = ok(s.run_tool("get_design", &json!({})));
            let object = r["objects"]
                .as_array()
                .unwrap()
                .iter()
                .find(|o| o["name"] == "bar")
                .unwrap();
            assert_eq!(object["settings"]["trim_before"], expected);
        }
        assert!(
            s.run_tool(
                "set_object",
                &json!({"object": "bar", "trim_before": "yes"})
            )
            .is_error
        );
    }

    #[test]
    fn a_traced_picture_s_worth_of_steps_is_one_batch() {
        // 80 small squares: more than a batch used to take.
        let mut svg = String::from(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">"##,
        );
        for k in 0..80 {
            svg += &format!(
                r##"<rect id="p{k}" x="{}" y="{}" width="6" height="6" fill="#c00000"/>"##,
                (k % 10) * 9,
                (k / 10) * 9
            );
        }
        svg += "</svg>";
        let mut s = Studio::with_file(None, None);
        s.set_document(zigzag::document::Document::from_svg(&svg, "t", None).unwrap());
        s.replan();
        let names: Vec<String> = (0..80).map(|k| format!("p{k}")).collect();
        // One step each, in one batch.
        let steps: Vec<Value> = names
            .iter()
            .map(|n| json!({ "tool": "set_object", "arguments": { "object": n, "angle": 30 } }))
            .collect();
        let undo0 = s.ed.undo.len();
        let r = s.run_tool("batch", &json!({ "steps": steps, "terse": true }));
        assert!(!r.is_error, "{}", text_of(&r));
        assert_eq!(s.ed.undo.len(), undo0 + 1);
        // And all of them named in one step (each is a step of its own
        // inside: not counted against the batch).
        let r = s.run_tool("set_object", &json!({ "objects": names, "color": "#0000c0" }));
        assert!(!r.is_error, "{}", text_of(&r));
        assert!(s.ed.doc.shapes.iter().all(|x| x.color == [0, 0, 0xc0]));
        // Past the bound: said, with what to do.
        let many: Vec<Value> = (0..300)
            .map(|_| json!({ "tool": "get_design", "arguments": {} }))
            .collect();
        let r = s.run_tool("batch", &json!({ "steps": many }));
        assert!(r.is_error && text_of(&r).contains("at most 256"), "{}", text_of(&r));
    }

    #[test]
    fn an_agents_cut_stop_or_join_is_marked_its_and_leaves_the_sewing_order() {
        // Four squares of one thread, drawn in an order that isn't the
        // shortest way round them: sewn a, c, d, b.
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="40mm" viewBox="0 0 100 40">
            <rect id="a" x="2" y="5" width="8" height="8" fill="#c00000"/>
            <rect id="b" x="80" y="5" width="8" height="8" fill="#c00000"/>
            <rect id="c" x="14" y="5" width="8" height="8" fill="#c00000"/>
            <rect id="d" x="66" y="5" width="8" height="8" fill="#c00000"/>
        </svg>"##;
        let sewn = |s: &Studio| -> Vec<String> {
            s.ed.design.sew_order.iter().map(|&i| s.ed.names[i].clone()).collect()
        };
        let of = |s: &Studio, n: &str| s.ed.names.iter().position(|m| m == n).unwrap();
        let fresh = || {
            let mut s = Studio::with_file(None, None);
            s.set_document(zigzag::document::Document::from_svg(svg, "t", None).unwrap());
            s.replan();
            s
        };
        // One call: c runs on to d, as the agent saw them listed; marked
        // as an agent's (the lists show it as they show ZigZag's own).
        let mut s = fresh();
        let was = sewn(&s);
        assert_eq!(was, ["a", "c", "d", "b"]);
        let (undo0, cuts) = (s.ed.undo.len(), s.ed.design.trim_count());
        let r = s.run_tool("set_object", &json!({ "object": "c", "join": "run", "terse": true }));
        assert!(!r.is_error, "{r:?}");
        s.replan();
        assert_eq!(sewn(&s), was);
        let c = of(&s, "c");
        let p = &s.ed.doc.shapes[c].params;
        assert_eq!((p.join, p.agent_set), (Some(zigzag::params::Join::Run), Some(true)));
        assert_eq!(s.ed.undo.len(), undo0 + 1, "one undo step");
        assert_eq!(s.ed.design.trim_count() + 1, cuts, "the cut from c to d, sewn across");
        // Taken off again by the agent: no longer marked.
        s.run_tool("set_object", &json!({ "object": "c", "join": null }));
        assert_eq!(s.ed.doc.shapes[of(&s, "c")].params.agent_set, None);
        // A batch: cuts after two of them, each named as it was listed;
        // the order holds, in the batch's one undo step.
        let mut s = fresh();
        let undo0 = s.ed.undo.len();
        let r = s.run_tool(
            "batch",
            &json!({ "steps": [
                { "tool": "set_object", "arguments": { "object": "a", "trim": true } },
                { "tool": "set_object", "arguments": { "object": "d", "trim": true } },
            ] }),
        );
        assert!(!r.is_error, "{r:?}");
        s.replan();
        assert_eq!(sewn(&s), was);
        for n in ["a", "d"] {
            let p = &s.ed.doc.shapes[of(&s, n)].params;
            assert_eq!((p.trim, p.agent_set), (Some(true), Some(true)), "{n}");
        }
        assert_eq!(s.ed.undo.len(), undo0 + 1, "one undo step");
        // A batch that puts things in an order of its own keeps that
        // order: the one it left them in is the one it means.
        let mut s = fresh();
        let r = s.run_tool(
            "batch",
            &json!({ "steps": [
                { "tool": "set_object", "arguments": { "object": "a", "trim": true } },
                { "tool": "move_object", "arguments": { "object": "d", "to": 0 } },
            ] }),
        );
        assert!(!r.is_error, "{r:?}");
        s.replan();
        assert_eq!(s.ed.names[0], "d", "{:?}", s.ed.names);
        assert_eq!(sewn(&s)[0], "d", "{:?}", sewn(&s));
        // One the person set stays theirs, whatever an agent adds to it.
        let mut s = fresh();
        let c = of(&s, "c");
        s.ed.doc.shapes[c].params.trim = Some(true);
        s.run_tool("set_object", &json!({ "object": "c", "stop": true }));
        let p = &s.ed.doc.shapes[of(&s, "c")].params;
        assert_eq!((p.trim, p.stop, p.agent_set), (Some(true), Some(true), None));
        // Under Cap order nothing's put in another order (the layers
        // would be restacked): the setting alone.
        let mut s = fresh();
        s.ed.doc.settings.hat_order = true;
        s.replan();
        let before: Vec<String> = s.ed.names.clone();
        s.run_tool("set_object", &json!({ "object": "c", "trim": true }));
        assert_eq!(s.ed.names, before);
        assert!(s.ed.doc.shapes.iter().all(|x| x.params.keep.is_none()));
        let mut s = fresh();
        // Read back from the file's ids.
        s.run_tool(
            "batch",
            &json!({ "steps": [
                { "tool": "set_object", "arguments": { "object": "a", "trim": true } },
                { "tool": "set_object", "arguments": { "object": "d", "trim": true } },
            ] }),
        );
        let again = zigzag::document::Document::from_svg(&s.ed.doc.to_svg().unwrap(), "t", None).unwrap();
        assert!(again.shapes.iter().filter(|x| x.params.agent_set == Some(true)).count() == 2);
    }

    #[test]
    fn the_agent_groups_objects_by_name_and_sees_which_group_each_is_in() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="30mm" viewBox="0 0 60 30">
            <rect id="sky" x="0" y="0" width="60" height="30" fill="#203040"/>
            <rect id="wave_one" x="5" y="18" width="50" height="3" fill="#f0e0c0"/>
            <rect id="wave_two" x="5" y="23" width="50" height="3" fill="#f0e0c0"/>
            <rect id="sun" x="40" y="4" width="8" height="8" fill="#f0a020"/>
        </svg>"##;
        let mut s = Studio::with_file(None, None);
        ok(s.run_tool("add_svg", &json!({"svg": svg, "replace": true})));
        let group = |s: &mut Studio, name: &str| -> Value {
            let r = ok(s.run_tool("get_design", &json!({})));
            r["objects"]
                .as_array()
                .unwrap()
                .iter()
                .find(|o| o["name"] == name)
                .unwrap_or_else(|| panic!("no {name}"))["group"]
                .clone()
        };
        let run = |s: &mut Studio, tool: &str, args: Value| !s.run_tool(tool, &args).is_error;
        assert_eq!(group(&mut s, "wave one"), Value::Null);
        // A group is of things that belong together, and says what it is.
        let waves = json!(["wave one", "wave two"]);
        assert!(!run(&mut s, "group_objects", json!({"objects": waves})), "no name");
        assert!(!run(&mut s, "group_objects", json!({"objects": ["sun"], "name": "sun"})));
        let undo = s.ed.undo.len();
        assert!(run(&mut s, "group_objects", json!({"objects": waves, "name": "Waves"})));
        assert_eq!(s.ed.undo.len(), undo + 1, "one step");
        assert_eq!(group(&mut s, "wave one"), json!("Waves"));
        assert_eq!(group(&mut s, "wave two"), json!("Waves"));
        assert_eq!(group(&mut s, "sun"), Value::Null);
        assert_eq!(group(&mut s, "sky"), Value::Null);
        // Into a group that's there, by its name; not one that isn't.
        assert!(run(&mut s, "group_objects", json!({"objects": ["sun"], "into": "waves"})));
        assert_eq!(group(&mut s, "sun"), json!("Waves"));
        // (Sewn with the group, so it's listed as one: not in two parts.)
        let members = s.group_members("Waves");
        assert_eq!(members.len(), 3);
        assert_eq!(s.group_run("Waves", members[0]), members);
        assert!(!run(&mut s, "group_objects", json!({"objects": ["sky"], "into": "clouds"})));
        // One shape, or a shape and its own outline, is no group.
        s.set_selection(&[0]);
        assert!(!s.action_enabled(crate::commands::Action::Group));
        assert!(!s.action_enabled(crate::commands::Action::Ungroup));
        let waves_now = s.group_members("Waves");
        s.set_selection(&waves_now[..1]);
        assert!(s.action_enabled(crate::commands::Action::Ungroup));
        // Out again: the one, then every one (a second time there's nothing to do).
        assert!(run(&mut s, "ungroup_objects", json!({"objects": "sun"})));
        assert_eq!(group(&mut s, "sun"), Value::Null);
        assert_eq!(group(&mut s, "wave two"), json!("Waves"));
        assert!(run(&mut s, "ungroup_objects", json!({"objects": "all"})));
        assert_eq!(group(&mut s, "wave two"), Value::Null);
        assert!(!run(&mut s, "ungroup_objects", json!({"objects": "all"})));
        // What it's told: how to group what it draws, and that it can.
        assert!(INSTRUCTIONS.contains("group_objects"));
        let specs = tool_specs();
        let add = specs
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == "add_svg")
            .unwrap();
        assert!(add["description"].as_str().unwrap().contains("parts of one thing"));
    }

    #[test]
    fn blend_is_a_document_setting_that_saves_and_comes_back() {
        let mut s = Studio::with_file(None, None);
        ok(s.run_tool("add_svg", &json!({ "svg": BADGE, "replace": true })));
        assert!(
            s.run_tool("set_document", &json!({ "blend_mm": 40 }))
                .is_error
        );
        ok(s.run_tool("set_document", &json!({ "blend_mm": 8 })));
        let d = ok(s.run_tool("get_design", &json!({})));
        assert_eq!(d["document"]["blend_mm"], 8.0);
        assert!(d["stats"]["blended_gaps"].is_u64());
        assert_eq!(s.ed.doc.plan_options().blend, 80.0);
        // In the file, and back from it.
        let svg = s.ed.doc.to_svg().unwrap();
        assert!(svg.contains("blend=8"), "{}", &svg[..200.min(svg.len())]);
        let back = zigzag::document::Document::from_svg(&svg, "x", None).unwrap();
        assert_eq!(back.settings.blend_mm, 8.0);
    }

    #[test]
    fn a_cut_is_listed_and_routed_by_hand_or_along_a_drawn_line() {
        let mut s = Studio::with_file(None, None);
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="80mm" height="20mm" viewBox="0 0 80 20">
            <rect id="left" x="0" y="0" width="10" height="10" fill="#aa0000"/>
            <rect id="right" x="60" y="0" width="10" height="10" fill="#aa0000"/></svg>"##;
        ok(s.run_tool("add_svg", &json!({ "svg": svg, "replace": true })));
        // One cut, between the two, with where its ends are.
        let cuts = ok(s.run_tool("get_cuts", &json!({})));
        let list = cuts["cuts"].as_array().unwrap();
        assert_eq!(list.len(), 1, "{cuts}");
        assert_eq!(list[0]["after"], "left");
        assert_eq!(list[0]["begins_on"], "right");
        assert!(list[0]["gap_mm"].as_f64().unwrap() > 40.0);
        // (Too far to look for a way: nothing said about it.)
        assert!(list[0].get("straight_crosses").is_none(), "{cuts}");
        let trims = s.ed.design.trim_count();
        // Routed by the agent: gone, kept in the file, and undone in one.
        let r = ok(s.run_tool(
            "set_object",
            &json!({ "object": "right", "route_mm": [[-10.0, 12.0], [10.0, 12.0]] }),
        ));
        assert_eq!(
            r["settings"]["route_mm"],
            json!([[-10.0, 12.0], [10.0, 12.0]])
        );
        assert_eq!(s.ed.design.trim_count(), trims - 1);
        assert!(s.ed.doc.to_svg().unwrap().contains("via=-10:12+10:12"));
        let cuts = ok(s.run_tool("get_cuts", &json!({})));
        assert_eq!(cuts["routed_by_hand"][0]["to"], "right");
        // Laid across the open cloth, it shows: how much, and the object
        // it's drawn to has a problem saying so.
        let way = &cuts["routed_by_hand"][0];
        assert!(way["shows_mm"].as_f64().unwrap() > 10.0, "{way}");
        assert!(way["on_cloth_mm"].as_f64().unwrap() > 10.0, "{way}");
        assert!(way["sewn_mm"].as_f64().unwrap() >= way["shows_mm"].as_f64().unwrap());
        let right = s.ed.names.iter().position(|n| n == "right");
        assert!(
            s.ed.issues
                .iter()
                .any(|i| i.shape == right && i.message.starts_with("Drawn thread route shows")),
            "{:?}",
            s.ed.issues
        );
        ok(s.run_tool(
            "set_object",
            &json!({ "object": "right", "route_mm": null }),
        ));
        assert_eq!(s.ed.design.trim_count(), trims);
        // By hand: a line drawn from one to the other, and the menu's
        // Route Thread Along Path with it and the object selected.
        let line = r##"<svg xmlns="http://www.w3.org/2000/svg" width="80mm" height="20mm" viewBox="0 0 80 20">
            <path id="way" d="M10 12 L30 16 L60 12" stroke="#000" stroke-width="0.3" fill="none"/></svg>"##;
        ok(s.run_tool("add_svg", &json!({ "svg": line })));
        let at = |s: &Studio, n: &str| s.ed.names.iter().position(|x| x == n).unwrap();
        let (way, right) = (at(&s, "way"), at(&s, "right"));
        s.set_selection(&[way, right]);
        assert_eq!(s.route_pair(), Some((way, right)));
        let undo = s.ed.undo.len();
        s.route_along_selected();
        assert!(!s.ed.names.iter().any(|n| n == "way"), "the line is used up");
        let right = at(&s, "right");
        assert_eq!(
            s.ed.doc.shapes[right].params.via.as_ref().map(Vec::len),
            Some(3)
        );
        assert_eq!(s.ed.undo.len(), undo + 1, "one step");
        assert_eq!(s.ed.design.trim_count(), trims - 1);
        // Its route back as a line to reshape, and put back from that alone.
        s.set_selection(&[right]);
        s.edit_route_as_path();
        let guide = s.sel_indices()[0];
        assert_eq!(s.ed.doc.shapes[guide].params.kind, Some(Kind::Skip));
        assert!(s.route_pair().is_some(), "the line knows whose it is");
        s.route_along_selected();
        let right = at(&s, "right");
        assert!(s.ed.doc.shapes[right].params.via.is_some());
        s.set_selection(&[right]);
        s.clear_routes();
        assert!(s.ed.doc.shapes[at(&s, "right")].params.via.is_none());
        assert_eq!(s.ed.design.trim_count(), trims);
    }

    #[test]
    fn a_motif_drawn_by_hand_or_by_an_agent_is_kept_and_sewn() {
        let mut s = Studio::with_file(None, None);
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="40mm" height="40mm" viewBox="0 0 40 40">
            <rect id="leaf" x="5" y="5" width="30" height="30" fill="#2a7a2a"/>
            <path id="wave" d="M0 0 L2 3 L4 0" stroke="#000" stroke-width="0.3" fill="none"/></svg>"##;
        ok(s.run_tool("add_svg", &json!({ "svg": svg, "replace": true })));
        let at = |s: &Studio, n: &str| s.ed.names.iter().position(|x| x == n).unwrap();
        let plain = s.ed.design.stitch_count();
        // By hand: the line and the shape selected, Use as Motif.
        let (wave, leaf) = (at(&s, "wave"), at(&s, "leaf"));
        s.set_selection(&[wave, leaf]);
        assert_eq!(s.motif_pair(), Some((wave, vec![leaf])));
        let undo = s.ed.undo.len();
        s.use_as_motif();
        assert!(!s.ed.names.iter().any(|n| n == "wave"), "the line is used up");
        assert_eq!(s.ed.undo.len(), undo + 1, "one step");
        let leaf = at(&s, "leaf");
        let p = &s.ed.doc.shapes[leaf].params;
        assert_eq!(p.motif, Some(vec![vec![(0.0, 0.0), (2.0, 3.0), (4.0, 0.0)]]));
        assert_eq!(p.kind.unwrap_or(Kind::Fill), Kind::Fill, "a patterned fill");
        assert_ne!(s.ed.design.stitch_count(), plain);
        // Kept in the file, and read back from it.
        let saved = s.ed.doc.to_svg().unwrap();
        assert!(saved.contains("motif=0:0+2:3+4:0"), "{saved}");
        let back = zigzag::svg::load(saved.as_bytes()).unwrap();
        assert!(back.iter().any(|b| b.params.motif == s.ed.doc.shapes[leaf].params.motif));
        // By an agent: a motif fill of its own lines, tiled and laid out.
        let r = ok(s.run_tool(
            "set_object",
            &json!({ "object": "leaf", "kind": "motif",
                     "motif": [[[0, 0], [1.5, -2], [3, 0]]], "tile_mm": [3, 2.5], "layout": "grid" }),
        ));
        assert_eq!(r["settings"]["layout"], "grid");
        assert_eq!(r["settings"]["tile_mm"], json!([3.0, 2.5]));
        assert_eq!(r["settings"]["motif_problems"], json!([]), "{r}");
        let open = s.ed.design.stitch_count();
        assert!(open > 50 && open * 3 < plain, "{open} vs {plain}");
        // A line along the rows of a fill won't show: said.
        let r = ok(s.run_tool(
            "set_object",
            &json!({ "object": "leaf", "kind": "fill", "motif": [[[0, 0], [4, 0]]], "tile_mm": [4, 2] }),
        ));
        assert!(
            r["settings"]["motif_problems"][0].as_str().unwrap().contains("along the fill's rows"),
            "{r}"
        );
        // As SVG path data in mm, as agents tend to write it: its lines,
        // curves flattened, from their top-left corner.
        let r = ok(s.run_tool(
            "set_object",
            &json!({ "object": "leaf", "kind": "motif",
                     "motif": "M4 4 C1.7 2.7 2.6 1.5 4 1.5 C5.4 1.5 6.3 2.7 4 4", "tile_mm": [8, 8] }),
        ));
        let m = s.ed.doc.shapes[at(&s, "leaf")].params.motif.clone().unwrap();
        assert_eq!(m.len(), 1, "{r}");
        assert!(m[0].len() > 4, "curves flattened: {m:?}");
        let (x0, y0) = m[0].iter().fold((f64::MAX, f64::MAX), |a, q| (a.0.min(q.0), a.1.min(q.1)));
        assert!(x0.abs() < 0.01 && y0.abs() < 0.01, "from its top-left: {m:?}");
        // (Not taken for an object's name.)
        assert!(s.run_tool("set_object", &json!({ "object": "leaf", "motif": "M1 1" })).is_error);
        ok(s.run_tool("set_object", &json!({ "object": "leaf", "motif": null })));
        assert!(s.ed.doc.shapes[at(&s, "leaf")].params.motif.is_none());
        assert!(s.run_tool("set_object", &json!({ "object": "leaf", "motif": [[[0, 0]]] })).is_error);
    }

    #[test]
    fn a_cut_says_what_it_crosses_and_the_way_that_shows_least() {
        let mut s = Studio::with_file(None, None);
        // Two red squares on a red ground, a black bar between them.
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="40mm" height="40mm" viewBox="0 0 40 40">
            <rect id="ground" x="0" y="0" width="40" height="40" fill="#d20a0a"/>
            <rect id="bar" x="18" y="8" width="4" height="9" fill="#000000"/>
            <rect id="left" x="8" y="10" width="5" height="5" fill="#c80000"/>
            <rect id="right" x="27" y="10" width="5" height="5" fill="#c80000"/></svg>"##;
        ok(s.run_tool("add_svg", &json!({ "svg": svg, "replace": true })));
        let cuts = ok(s.run_tool("get_cuts", &json!({})));
        let cut = cuts["cuts"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["begins_on"] == "right")
            .unwrap_or_else(|| panic!("{cuts}"))
            .clone();
        // Straight across is over the bar, as plain as it gets.
        let over: Vec<&str> = cut["straight_crosses"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|c| c["over"].as_str())
            .collect();
        assert!(over.contains(&"bar") && over.contains(&"ground"), "{cut}");
        // Round it is on the red all the way: taken as the route, the
        // cut is gone.
        let way = &cut["least_seen_way"];
        assert_eq!(way["straight"], false, "{cut}");
        let trims = s.ed.design.trim_count();
        ok(s.run_tool(
            "set_object",
            &json!({ "object": "right", "route_mm": way["way_mm"] }),
        ));
        assert_eq!(s.ed.design.trim_count(), trims - 1);
        // Or left to the planner, with that much Blend.
        ok(s.run_tool(
            "set_object",
            &json!({ "object": "right", "route_mm": null }),
        ));
        let (needs, length) = (
            way["needs_blend_mm"].as_f64().unwrap(),
            way["length_mm"].as_f64().unwrap(),
        );
        assert!(needs < length + 1.0, "all of it on its own red: {way}");
        assert!(
            way["way_mm"].as_array().unwrap().len() <= 6,
            "in few points: {way}"
        );
    }

    #[test]
    fn agent_workflow_end_to_end() {
        let mut s = Studio::with_file(None, None);
        let r = ok(s.run_tool(
            "add_svg",
            &json!({ "svg": BADGE, "width_mm": 50.0, "replace": true }),
        ));
        assert_eq!(r["added"].as_array().unwrap().len(), 4);
        let design = ok(s.run_tool("get_design", &json!({})));
        let w = design["stats"]["width_mm"].as_f64().unwrap();
        assert!((w - 50.0).abs() < 1.5, "scaled to 50 mm: {w}");
        let names: Vec<String> = design["objects"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| o["name"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(names, ["patch", "ring", "bar", "stitchline"]);

        // Ring and bar as satin columns; thread color; fabric for a thin cap.
        let ring = ok(s.run_tool("set_object", &json!({ "object": "ring", "kind": "satin" })));
        assert_eq!(ring["kind"], "satin");
        assert!(ring["problems"].as_array().unwrap().is_empty(), "{ring}");
        ok(s.run_tool("set_object", &json!({ "object": 2, "kind": "satin", "color": "#ffb703", "satin_underlay": ["center", "contour"] })));
        let bad = s.run_tool(
            "set_object",
            &json!({ "object": "stitchline", "kind": "fill" }),
        );
        // (A line can be filled, closed into a shape; a straight one has
        // nothing inside to fill.)
        assert!(bad.is_error && text(&bad).contains("straight"), "{}", text(&bad));
        ok(s.run_tool(
            "set_document",
            &json!({ "fabric": "thin-cap", "hat_order": true, "preview_color": "#c1121f" }),
        ));

        // Preview is a real PNG with a summary.
        let img = s.run_tool("render_preview", &json!({ "width_px": 400 }));
        assert!(!img.is_error);
        let png = img
            .content
            .iter()
            .find_map(|c| match c {
                Content::Image(b) => Some(b.clone()),
                _ => None,
            })
            .unwrap();
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        assert!(text(&img).contains("Sewing order"));

        // Undo the last change (document settings).
        ok(s.run_tool("undo", &json!({})));
        assert_eq!(s.ed.doc.settings.fabric, "standard");
        ok(s.run_tool("set_document", &json!({ "fabric": "thin-cap" })));

        // Save, reopen, everything is still there.
        let dir = std::env::temp_dir().join(format!("zigzag-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("badge.svg");
        let r = s.run_tool("save", &json!({ "path": path.to_str().unwrap() }));
        assert!(!r.is_error, "{}", text(&r));
        let reopened = Document::open(&path).unwrap();
        assert_eq!(reopened.settings.fabric, "thin-cap");
        let bar = reopened
            .shapes
            .iter()
            .find(|x| zigzag::svg::name_words(&x.id) == vec!["bar"])
            .unwrap();
        assert_eq!(bar.params.kind, Some(Kind::Satin));
        assert_eq!(bar.color, [0xff, 0xb7, 0x03]);
        assert_eq!(
            bar.params.satin_underlay,
            Some(underlay::CENTER | underlay::CONTOUR)
        );

        let pes = dir.join("badge.pes");
        let r = s.run_tool(
            "export",
            &json!({ "format": "pes", "path": pes.to_str().unwrap() }),
        );
        assert!(!r.is_error, "{}", text(&r));
        assert!(std::fs::read(&pes).unwrap().starts_with(b"#PES0001"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn agents_can_set_a_document_up_for_a_machine() {
        let mut s = Studio::with_file(None, None);
        let doc = |s: &mut Studio| ok(s.run_tool("get_design", &json!({})))["document"].clone();
        assert!(doc(&mut s)["machine"].is_null());
        let list = ok(s.run_tool("list_machines", &json!({})));
        let melco = list["machines"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["id"] == "melco-summit")
            .unwrap();
        assert_eq!(melco["hoops"], json!(["410x393"]));
        assert_eq!(
            (
                &melco["format"],
                &melco["yours"],
                &melco["sewn_from_zigzag"]
            ),
            (&json!("exp"), &json!(false), &json!(false))
        );
        assert!(list["document"].is_null() && list["new_documents"].is_null());
        // By name: an empty document goes to the machine's default hoop,
        // which is named for the machine when no standard hoop is that size.
        ok(s.run_tool("set_document", &json!({ "machine": "Melco Summit" })));
        let d = doc(&mut s);
        assert_eq!(
            d["machine"],
            json!({ "id": "melco-summit", "name": "Melco Summit", "format": "exp" })
        );
        assert_eq!(d["hoop"]["id"], "410x393");
        assert_eq!(d["hoop"]["name"], "410 × 393 mm · Melco Summit");
        // (The machine is the app's: new documents start with it too.)
        assert_eq!(s.ws.machines.current.as_deref(), Some("melco-summit"));
        // Replacing the artwork keeps the document's settings.
        ok(s.run_tool("set_document", &json!({ "fabric": "thin-cap" })));
        ok(s.run_tool(
            "add_svg",
            &json!({ "svg": BADGE, "width_mm": 50.0, "replace": true }),
        ));
        let d = doc(&mut s);
        assert_eq!(
            (&d["machine"]["id"], &d["hoop"]["id"], &d["fabric"]),
            (
                &json!("melco-summit"),
                &json!("410x393"),
                &json!("thin-cap")
            )
        );
        // Export without a format writes the file the machine reads.
        let dir = std::env::temp_dir().join(format!("zigzag-machine-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let out = dir.join("badge.exp");
        let r = s.run_tool("export", &json!({ "path": out.to_str().unwrap() }));
        assert!(!r.is_error, "{}", text(&r));
        let exp =
            zigzag::formats::write_format_with(&s.ed.design, "exp", &s.ed.doc.settings.export_options())
                .unwrap();
        assert_eq!(std::fs::read(&out).unwrap(), exp);
        // But only to a path that ends in it: never over any file at all.
        let other = dir.join("notes.txt");
        std::fs::write(&other, "mine").unwrap();
        let r = s.run_tool("export", &json!({ "path": other.to_str().unwrap() }));
        assert!(r.is_error && text(&r).contains("must end in .exp"), "{}", text(&r));
        assert_eq!(std::fs::read_to_string(&other).unwrap(), "mine");
        // A hoop given along with the machine is the hoop.
        ok(s.run_tool(
            "set_document",
            &json!({ "machine": "brother-5x7", "hoop": "100x100" }),
        ));
        assert_eq!(doc(&mut s)["hoop"]["id"], "100x100");
        // A design in a hoop the next machine has stays in it; in one it
        // hasn't, it moves to that machine's default.
        ok(s.run_tool("set_document", &json!({ "machine": "brother-pr" })));
        assert_eq!(doc(&mut s)["hoop"]["id"], "100x100");
        ok(s.run_tool("set_document", &json!({ "machine": "janome-550e" })));
        assert_eq!(doc(&mut s)["hoop"]["id"], "200x360");
        // No machine again: the hoop stays, and export needs its format,
        // from the call or from what the path ends in.
        ok(s.run_tool("set_document", &json!({ "machine": "none" })));
        let d = doc(&mut s);
        assert!(d["machine"].is_null());
        assert_eq!(d["hoop"]["id"], "200x360");
        let r = s.run_tool("export", &json!({ "path": out.to_str().unwrap() }));
        assert!(!r.is_error, "{}", text(&r));
        let plain = dir.join("badge");
        let r = s.run_tool("export", &json!({ "path": plain.to_str().unwrap() }));
        assert!(
            r.is_error && text(&r).contains("format is required"),
            "{}",
            text(&r)
        );
        let r = s.run_tool("set_document", &json!({ "machine": "nope" }));
        assert!(
            r.is_error && text(&r).contains("melco-summit"),
            "{}",
            text(&r)
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn agents_can_set_the_shortest_stitch_and_the_locks() {
        let mut s = Studio::with_file(None, None);
        ok(s.run_tool(
            "add_svg",
            &json!({ "svg": BADGE, "width_mm": 50.0, "replace": true }),
        ));
        let doc = |s: &mut Studio| ok(s.run_tool("get_design", &json!({})))["document"].clone();
        let d = doc(&mut s);
        assert_eq!(d["min_stitch_mm"], zigzag::document::DEFAULT_MIN_STITCH_MM);
        assert_eq!(
            d["lock"],
            json!({ "style": "back", "length_mm": 0.4, "count": 4 })
        );
        // The stitches of the file as written, shortest first.
        let dir = std::env::temp_dir().join(format!("zigzag-minst-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let out = dir.join("badge.dst");
        let shortest = |s: &mut Studio| {
            let r = s.run_tool(
                "export",
                &json!({ "format": "dst", "path": out.to_str().unwrap() }),
            );
            assert!(!r.is_error, "{}", text(&r));
            let data = std::fs::read(&out).unwrap();
            let back = zigzag::formats::read::read_stitch_file(&data, "dst").unwrap();
            let mut lens: Vec<f64> = Vec::new();
            for b in &back.blocks {
                for r in &b.runs {
                    // (Not the needle going down where a jump landed:
                    // that's no stitch, and reads back as no distance.)
                    lens.extend(r.windows(2).map(|w| w[0].dist(w[1])).filter(|l| *l > 0.0));
                }
            }
            (
                lens.iter().copied().fold(f64::INFINITY, f64::min),
                lens.len(),
            )
        };
        let (usual, n_usual) = shortest(&mut s);
        assert!(usual < 4.0, "the usual file has stitches under 0.4 mm");
        // A machine that drops short stitches: none in the file, locks
        // included, and about as many stitches as before.
        ok(s.run_tool("set_document", &json!({ "machine": "melco-summit" })));
        assert_eq!(doc(&mut s)["min_stitch_mm"], 0.4);
        let (min, n) = shortest(&mut s);
        assert!(min >= 4.0, "a {min} stitch");
        assert!(n as f64 > n_usual as f64 * 0.97, "{n} of {n_usual}");
        // Given values win over the machine's, and a lock can change in part.
        let d = ok(s.run_tool(
            "set_document",
            &json!({ "machine": "melco-summit", "min_stitch_mm": 0.6, "lock": { "style": "triangle" } }),
        ));
        assert_eq!(d["min_stitch_mm"], 0.6);
        assert_eq!(
            d["lock"],
            json!({ "style": "triangle", "length_mm": 0.4, "count": 6 })
        );
        let d = ok(s.run_tool(
            "set_document",
            &json!({ "lock": { "count": 3, "length_mm": 0.5 } }),
        ));
        assert_eq!(
            d["lock"],
            json!({ "style": "triangle", "length_mm": 0.5, "count": 3 })
        );
        let (min, _) = shortest(&mut s);
        assert!(min >= 6.0, "a {min} stitch");
        // No locks: fewer stitches, the same cuts.
        let (_, with) = shortest(&mut s);
        let d = ok(s.run_tool("set_document", &json!({ "lock": "none" })));
        assert_eq!(d["lock"], json!({ "style": "none" }));
        let (_, without) = shortest(&mut s);
        assert!(without < with);
        // A machine that says nothing of either puts the usual back.
        let d = ok(s.run_tool("set_document", &json!({ "machine": "brother-5x7" })));
        assert_eq!(d["min_stitch_mm"], zigzag::document::DEFAULT_MIN_STITCH_MM);
        assert_eq!(d["lock"]["style"], "back");
        for bad in [
            json!({ "min_stitch_mm": 3 }),
            json!({ "lock": { "style": "knot" } }),
        ] {
            assert!(s.run_tool("set_document", &bad).is_error, "{bad}");
        }
        let list = ok(s.run_tool("list_machines", &json!({})));
        let melco = list["machines"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["id"] == "melco-summit")
            .unwrap();
        assert_eq!(melco["min_stitch_mm"], 0.4);
        assert!(melco["lock"].is_null());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_terse_answer_says_ok_what_was_added_and_what_is_newly_wrong() {
        let mut s = Studio::with_file(None, None);
        // Adding: the objects' names, not the objects.
        let r = ok(s.run_tool(
            "add_svg",
            &json!({ "svg": BADGE, "width_mm": 50.0, "terse": true }),
        ));
        let added = r["added"].as_array().unwrap().clone();
        assert!(
            added.len() >= 3 && added.iter().all(Value::is_string),
            "{r}"
        );
        assert_eq!(r["ok"], true);
        assert!(r.get("total_objects").is_none(), "{r}");
        let bar = added
            .iter()
            .find(|n| n.as_str().unwrap().contains("bar"))
            .unwrap()
            .clone();
        // A change that breaks nothing: one line's worth.
        let full = text(&s.run_tool("set_object", &json!({ "object": bar, "kind": "satin" })));
        let r = s.run_tool(
            "set_object",
            &json!({ "object": bar, "kind": "fill", "terse": true }),
        );
        assert_eq!(ok(r), json!({ "ok": true, "new_problems": [] }));
        assert!(full.len() > 300, "the full answer is the whole object");
        // One that does: the problem it made, once.
        let r = ok(s.run_tool("set_document", &json!({ "hoop": "20x20", "terse": true })));
        let new = r["new_problems"].as_array().unwrap();
        assert_eq!(new.len(), 1, "{r}");
        assert!(
            new[0]["message"]
                .as_str()
                .unwrap()
                .contains("the hoop sews")
        );
        let r = ok(s.run_tool("set_document", &json!({ "fabric": "knit", "terse": true })));
        assert_eq!(r["new_problems"], json!([]), "still wrong, not newly wrong");
        assert_eq!(
            problem_kind("Design is 50.6 × 49.5 mm; the hoop sews 20 × 20 mm."),
            "Design is # × # mm; the hoop sews # × # mm."
        );
        // (The same problem either side of the hoop's middle; a hyphen
        // that isn't a sign stays.)
        assert_eq!(
            problem_kind("Needle holes pile up at -1.2, 3.0 mm (0.3-0.5 mm apart, 12-stitch)."),
            problem_kind("Needle holes pile up at 1.2, -3.0 mm (0.3-0.5 mm apart, 12-stitch).")
        );
        assert_eq!(problem_kind("at -1.2 mm, a 3-ply"), "at # mm, a #-ply");
        ok(s.run_tool("set_document", &json!({ "hoop": "100x100" })));
        // A batch: the count, what was added, what the reading steps found
        // and what's newly wrong; later steps still use earlier results.
        let steps = json!([
            { "tool": "add_svg", "arguments": { "svg": BADGE, "width_mm": 20.0, "x_mm": 30.0 } },
            { "tool": "set_object", "arguments": { "object": "$0.added.0.name", "kind": "contour" } },
            { "tool": "set_object", "arguments": { "object": "$0.added.1.name", "angle": 30 } },
            { "tool": "check_design", "arguments": {} },
        ]);
        let before = s.ed.doc.shapes.len();
        let full = text(&s.run_tool("batch", &json!({ "steps": steps })));
        ok(s.run_tool("undo", &json!({})));
        assert_eq!(s.ed.doc.shapes.len(), before);
        let r = s.run_tool("batch", &json!({ "steps": steps, "terse": true }));
        let short = text(&r);
        let r = ok(r);
        assert_eq!((&r["ok"], &r["steps"]), (&json!(true), &json!(4)));
        assert_eq!(r["added"].as_array().unwrap().len(), added.len());
        let kept = r["results"].as_array().unwrap();
        assert_eq!(kept.len(), 1);
        assert_eq!(
            (&kept[0]["step"], &kept[0]["tool"]),
            (&json!(3), &json!("check_design"))
        );
        assert!(r["new_problems"].is_array());
        assert!(
            short.len() * 4 < full.len(),
            "{} of {}",
            short.len(),
            full.len()
        );
        let first = s.ed.doc.shapes.len() - added.len();
        assert_eq!(s.ed.doc.shapes[first].params.kind, Some(Kind::Contour));
        // A sentence stays a sentence; a tool that only reads has nothing
        // to cut short; a failure says what failed.
        let dir = std::env::temp_dir().join(format!("zigzag-terse-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let out = dir.join("b.dst");
        let r = s.run_tool(
            "export",
            &json!({ "format": "dst", "path": out.to_str().unwrap(), "terse": true }),
        );
        assert!(
            !r.is_error && text(&r).starts_with("Wrote "),
            "{}",
            text(&r)
        );
        assert!(s.run_tool("get_design", &json!({ "terse": true })).is_error);
        let r = s.run_tool("set_object", &json!({ "object": "nope", "terse": true }));
        assert!(r.is_error);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn agents_can_say_how_narrow_a_satin_may_be() {
        let mut s = Studio::with_file(None, None);
        // A 0.9 mm satin line.
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 10"><path id="stem_satin" d="M2 5 L38 5" fill="none" stroke="#111" stroke-width="0.9"/></svg>"##;
        ok(s.run_tool("add_svg", &json!({ "svg": svg, "width_mm": 40.0 })));
        let narrow = |s: &mut Studio| {
            ok(s.run_tool("check_design", &json!({})))
                .to_string()
                .contains("too thin to look smooth")
        };
        assert!(narrow(&mut s));
        // How narrow is the person's (Settings › Checks), not an agent's
        // to change.
        assert!(s.run_tool("set_document", &json!({ "narrow_satin_mm": 0.8 })).is_error);
        s.ed.set_limits(zigzag::limits::Limits { narrowest_satin: 0.8, ..Default::default() });
        assert!(!narrow(&mut s));
        assert!(!s.ed.doc.to_svg().unwrap().contains("narrowsatin"));
        // And which way its stitches lean.
        let r = ok(s.run_tool("set_object", &json!({ "object": 0, "lean": 8 })));
        assert_eq!(r["settings"]["lean"], 8.0);
        assert!(s.ed.doc.to_svg().unwrap().contains("lean=8"));
        let r = ok(s.run_tool("set_object", &json!({ "object": 0, "lean": 200 })));
        assert_eq!(r["settings"]["lean"], 60.0);
        let r = ok(s.run_tool("set_object", &json!({ "object": 0, "lean": null })));
        assert_eq!(r["settings"]["lean"], 0.0);
        let r = ok(s.run_tool("set_object", &json!({ "object": 0, "split_randomness": 250 })));
        assert_eq!(r["settings"]["split_randomness"], 100.0);
        let r = ok(s.run_tool("set_object", &json!({ "object": 0, "split_randomness": null })));
        assert_eq!(r["settings"]["split_randomness"], 0.0);
        assert!(!s.ed.doc.to_svg().unwrap().contains("lean="));
        // Its zigzag is even unless it's said not to be (which is all a
        // file records).
        assert_eq!(r["settings"]["even"], true);
        // (A filled satin's corners: cut unless asked not to be, and then
        // mitred where that's clean, or everywhere.)
        if r["settings"].get("cut").is_some() {
            assert_eq!(r["settings"]["cut"], true);
            let c = ok(s.run_tool("set_object", &json!({ "object": 0, "cut": false })));
            assert_eq!(c["settings"]["cut"], false);
            assert_eq!(c["settings"]["mitred"], false);
            let c = ok(s.run_tool("set_object", &json!({ "object": 0, "mitred": true })));
            assert_eq!(c["settings"]["mitred"], true);
            let c = ok(s.run_tool("set_object", &json!({ "object": 0, "mitred": false })));
            assert_eq!(c["settings"]["mitred"], false);
            let c = ok(s.run_tool("set_object", &json!({ "object": 0, "cut": true })));
            assert_eq!(c["settings"]["cut"], true);
        }
        let r = ok(s.run_tool("set_object", &json!({ "object": 0, "even": false })));
        assert_eq!(r["settings"]["even"], false);
        assert!(s.ed.doc.to_svg().unwrap().contains("even=0"));
        let r = ok(s.run_tool("set_object", &json!({ "object": 0, "even": true })));
        assert_eq!(r["settings"]["even"], true);
        assert!(!s.ed.doc.to_svg().unwrap().contains("even="));
        // Rails are two of the object's own subpaths.
        for bad in [json!([1, 1]), json!([0, 1]), json!([1, 99]), json!("1+2")] {
            assert!(
                s.run_tool("set_object", &json!({ "object": 0, "rails": bad }))
                    .is_error
            );
        }
        assert!(!s.ed.doc.to_svg().unwrap().contains("rails="));
    }

    #[test]
    fn an_agent_reshapes_a_broken_out_column_point_by_point() {
        let mut s = Studio::with_file(None, None);
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 40"><path id="H_satin" fill="#123456" d="M10 10 L13 10 L13 19 L27 19 L27 10 L30 10 L30 30 L27 30 L27 21 L13 21 L13 30 L10 30 Z"/></svg>"##;
        ok(s.run_tool("add_svg", &json!({ "svg": svg, "width_mm": 20.0 })));
        ok(s.run_tool("break_into_columns", &json!({ "objects": 0 })));
        // A column reads as two rails and its rungs, points in mm.
        let p = ok(s.run_tool("get_path", &json!({ "object": 0 })));
        let subs = p["subpaths"].as_array().unwrap().clone();
        assert!(subs.len() >= 3, "{p}");
        assert_eq!(subs[0]["role"], "rail");
        assert_eq!(subs[1]["role"], "rail");
        assert!(subs[2..].iter().all(|x| x["role"] == "rung"), "{p}");
        let at = |v: &Value| (v[0].as_f64().unwrap(), v[1].as_f64().unwrap());
        let first = at(&subs[0]["points"][0]["at_mm"]);
        // Move a rail's point, by an amount and to a place.
        let r = ok(s.run_tool(
            "edit_path",
            &json!({ "object": 0, "edits": [{ "op": "move", "subpath": 1, "point": 1, "by_mm": [0.5, 0.0] }] }),
        ));
        let moved = at(&r["subpaths"][0]["points"][0]["at_mm"]);
        assert!(
            (moved.0 - first.0 - 0.5).abs() < 0.02 && (moved.1 - first.1).abs() < 0.02,
            "{r}"
        );
        assert_eq!(r["settings"]["rails"], json!([1, 2]), "still its rails");
        let undo = s.ed.undo.len();
        let r = ok(s.run_tool(
            "edit_path",
            &json!({ "object": 0, "edits": [{ "op": "move", "subpath": 1, "point": 1, "to_mm": [first.0, first.1] }] }),
        ));
        assert_eq!(s.ed.undo.len(), undo + 1, "one undo step a call");
        let back = at(&r["subpaths"][0]["points"][0]["at_mm"]);
        assert!((back.0 - first.0).abs() < 0.02 && (back.1 - first.1).abs() < 0.02);
        // A rung added across the column, a point added to a rail, and
        // both taken away again, in one call each.
        let n = r["subpaths"].as_array().unwrap().len();
        let rail_points = r["subpaths"][0]["points"].as_array().unwrap().len();
        let a = at(&r["subpaths"][0]["points"][0]["at_mm"]);
        let b = at(&r["subpaths"][1]["points"][0]["at_mm"]);
        let (ax, ay, bx, by) = (
            a.0 + (a.0 - b.0) * 0.1,
            a.1 + (a.1 - b.1) * 0.1 + 0.3,
            b.0 + (b.0 - a.0) * 0.1,
            b.1 + (b.1 - a.1) * 0.1 + 0.3,
        );
        let r = ok(s.run_tool(
            "edit_path",
            &json!({ "object": 0, "edits": [
                { "op": "add_subpath", "points_mm": [[ax, ay], [bx, by]] },
                { "op": "insert", "subpath": 1, "after": 1 }
            ] }),
        ));
        assert_eq!(r["subpaths"].as_array().unwrap().len(), n + 1);
        assert_eq!(r["subpaths"][n]["role"], "rung");
        assert_eq!(
            r["subpaths"][0]["points"].as_array().unwrap().len(),
            rail_points + 1
        );
        let r = ok(s.run_tool(
            "edit_path",
            &json!({ "object": 0, "edits": [
                { "op": "delete_subpath", "subpath": n + 1 },
                { "op": "delete", "subpath": 1, "point": 2 }
            ] }),
        ));
        assert_eq!(r["subpaths"].as_array().unwrap().len(), n);
        assert_eq!(
            r["subpaths"][0]["points"].as_array().unwrap().len(),
            rail_points
        );
        // What can't be done says why, and changes nothing.
        let before = s.ed.doc.to_svg().unwrap();
        for bad in [
            json!([{ "op": "delete_subpath", "subpath": 1 }]),
            json!([{ "op": "move", "subpath": 99, "point": 1, "by_mm": [1, 0] }]),
            json!([{ "op": "move", "subpath": 1, "point": 1 }]),
            // (Several subpaths: which one must be said.)
            json!([{ "op": "move", "point": 1, "by_mm": [1, 0] }]),
            json!([{ "op": "move", "subpath": 1, "point": 1, "by_mm": [1, 0] }, { "op": "bend" }]),
            json!([]),
        ] {
            assert!(
                s.run_tool("edit_path", &json!({ "object": 0, "edits": bad }))
                    .is_error,
                "{bad}"
            );
        }
        assert_eq!(s.ed.doc.to_svg().unwrap(), before);
        // It still sews, as a satin.
        let d = ok(s.run_tool("check_design", &json!({})));
        assert!(d.to_string().len() > 2);
        assert!(s.ed.doc.plan().stitch_count() > 100);
    }

    #[test]
    fn deleting_a_shape_then_its_outline_in_a_batch_goes_through() {
        // As an agent sent it: the leg, then the leg's outline (gone with it).
        let mut s = Studio::with_file(None, None);
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 40">
            <rect id="Leg" x="0" y="0" width="10" height="20" fill="#a86"/>
            <rect id="Paw" x="20" y="0" width="10" height="10" fill="#321"/>
            <rect id="Ear" x="20" y="20" width="10" height="10" fill="#654"/></svg>"##;
        ok(s.run_tool("add_svg", &json!({ "svg": svg, "replace": true })));
        ok(s.run_tool(
            "add_outline",
            &json!({ "objects": ["Leg", "Paw"], "kind": "run" }),
        ));
        assert!(s.ed.names.iter().any(|n| n == "Leg (outline)"));
        let r = ok(s.run_tool(
            "batch",
            &json!({ "steps": [
                { "tool": "delete_object", "arguments": { "object": "Leg" } },
                { "tool": "delete_object", "arguments": { "object": "Leg (outline)" } },
                { "tool": "delete_object", "arguments": { "objects": ["Paw", "Paw (outline)"] } }
            ] }),
        ));
        assert!(r.to_string().contains("already went with its shape"), "{r}");
        assert_eq!(s.ed.names, ["Ear"]);
        // A name that never was is still a mistake.
        assert!(
            s.run_tool("delete_object", &json!({ "object": "Tail (outline)" }))
                .is_error
        );
        assert!(
            s.run_tool("delete_object", &json!({ "object": "Tail" }))
                .is_error
        );
        assert_eq!(s.ed.names, ["Ear"]);
    }

    #[test]
    fn a_failed_batch_says_which_step_took_the_object_and_what_was_sent() {
        let mut s = Studio::with_file(None, None);
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 40">
            <rect id="Leg" x="0" y="0" width="10" height="20" fill="#a86"/>
            <rect id="Ear" x="20" y="20" width="10" height="10" fill="#654"/></svg>"##;
        ok(s.run_tool("add_svg", &json!({ "svg": svg, "replace": true })));
        let r = s.run_tool(
            "batch",
            &json!({ "steps": [
                { "tool": "set_object", "arguments": { "object": "Ear", "kind": "satin" } },
                { "tool": "delete_object", "arguments": { "object": "Leg" } },
                { "tool": "set_object", "arguments": { "object": "Leg", "color": "#ffffff" } }
            ] }),
        );
        assert!(r.is_error);
        let v: Value = serde_json::from_str(&text(&r)).unwrap();
        let e = v["error"].as_str().unwrap();
        assert!(e.contains("step 1 (delete_object) took it away"), "{e}");
        assert!(e.contains("send the batch again"), "{e}");
        assert_eq!(v["failed_step"]["step"], 2);
        assert_eq!(v["failed_step"]["arguments"]["color"], "#ffffff");
        assert_eq!(s.ed.names, ["Leg", "Ear"], "nothing changed");
        // A name that was never there: no story about an earlier step.
        let r = s.run_tool(
            "batch",
            &json!({ "steps": [{ "tool": "set_object", "arguments": { "object": "Tail", "kind": "run" } }] }),
        );
        let v: Value = serde_json::from_str(&text(&r)).unwrap();
        assert!(!v["error"].as_str().unwrap().contains("took it away"));
    }

    #[test]
    fn review_design_says_what_it_costs_and_what_wont_read() {
        let mut s = Studio::with_file(None, None);
        // Cream on a green patch, cream on the bare (cream) fabric, and two
        // red specks far apart.
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="80mm" height="40mm" viewBox="0 0 80 40">
            <rect id="Patch" x="0" y="0" width="40" height="40" fill="#2f5d3a"/>
            <rect id="On_patch" x="10" y="10" width="10" height="10" fill="#f3ead8"/>
            <rect id="On_fabric" x="50" y="10" width="10" height="10" fill="#f3ead8"/>
            <rect id="Speck_one" x="45" y="35" width="1" height="1" fill="#c0392b"/>
            <rect id="Speck_two" x="75" y="2" width="1" height="1" fill="#c0392b"/></svg>"##;
        ok(s.run_tool("add_svg", &json!({ "svg": svg, "replace": true })));
        ok(s.run_tool("set_document", &json!({ "preview_color": "#ece7dc" })));
        let r = s.run_tool("review_design", &json!({}));
        assert!(!r.is_error, "{}", text(&r));
        assert!(
            r.content.iter().any(|c| matches!(c, Content::Image(_))),
            "a picture at size"
        );
        let v: Value = serde_json::from_str(&text(&r)).unwrap();
        assert_eq!(v["cost"]["threads"], 3, "{v}");
        let trims = v["cost"]["trims"].as_u64().unwrap();
        assert!(trims >= 1, "{v}");
        let put_down: u64 = v["trims_by_object"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["trims"].as_u64().unwrap())
            .sum();
        assert_eq!(put_down, trims, "every trim put down to an object: {v}");
        let small: Vec<&str> = v["small_pieces"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x["object"].as_str().unwrap())
            .collect();
        assert!(
            small.contains(&"Speck one") && small.contains(&"Speck two"),
            "{small:?}"
        );
        assert_eq!(
            v["threads_close_to_fabric"].as_array().unwrap().len(),
            1,
            "{v}"
        );
        assert!(v["findings"].as_array().unwrap().len() >= 3, "{v}");
        // With nothing cream on the bare fabric, the cream on the patch is fine.
        ok(s.run_tool("delete_object", &json!({ "object": "On fabric" })));
        let v: Value =
            serde_json::from_str(&text(&s.run_tool("review_design", &json!({})))).unwrap();
        assert!(
            v["threads_close_to_fabric"].as_array().unwrap().is_empty(),
            "{v}"
        );
    }

    #[test]
    fn a_moved_or_renamed_problem_is_not_reported_as_new() {
        let mut s = Studio::with_file(None, None);
        ok(s.run_tool("add_svg", &json!({ "svg": BADGE, "replace": true })));
        s.ed.issues = vec![zigzag::checks::Issue {
            level: zigzag::checks::Level::Error,
            shape: Some(0),
            at: Some(P::new(-10.0, 0.0)),
            message: "1 stitch too short: under 0.4 mm (at -1 mm)".into(),
        }];
        let before = s.problems();
        s.ed.names[0] = "Renamed".into();
        s.ed.issues[0].at = Some(P::new(10.0, 0.0));
        s.ed.issues[0].message = "2 stitches too short: under 0.4 mm (at 1 mm)".into();
        assert!(s.new_problems(&before).is_empty());
        s.ed.doc.shapes.swap(0, 1);
        s.ed.issues[0].shape = Some(1);
        assert!(s.new_problems(&before).is_empty());
        s.ed.issues[0].shape = Some(0);
        assert_eq!(s.new_problems(&before).len(), 1);
    }

    #[test]
    fn failed_edits_do_not_report_problems_from_the_old_plan() {
        let mut s = Studio::with_file(None, None);
        ok(s.run_tool("add_svg", &json!({ "svg": BADGE, "replace": true })));
        let mut out = json!({ "ok": true, "new_problems": [] });
        s.ed.planner.failed = true;
        s.ws.report_new_problems(&s.ed, &mut out, &Problems::new());
        assert!(out["plan_failed"].is_string());
        assert!(out.get("new_problems").is_none());
    }

    #[test]
    fn review_and_checks_agree_beyond_thirty_issues_and_locate_stitches() {
        let mut s = Studio::with_file(None, None);
        let mut svg = String::from(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="80mm" height="30mm" viewBox="0 0 80 30">"#,
        );
        for i in 0..32 {
            svg.push_str(&format!(
                r#"<rect id="strip{i}" x="{}" y="5" width="1.8" height="18" fill="red"/>"#,
                2 * i
            ));
        }
        svg.push_str("</svg>");
        ok(s.run_tool("add_svg", &json!({ "svg": svg, "replace": true })));
        let checked = ok(s.run_tool("check_design", &json!({})));
        assert!(checked.as_array().unwrap().len() > 30);
        let review = ok(s.run_tool("review_design", &json!({})));
        assert_eq!(review["problems"], checked);
        let mut i = s.ed.issues[0].clone();
        i.at = Some(zigzag::geom::P::new(-12.3, 45.6));
        assert_eq!(issue_json(&i, &s.ed.names)["at_mm"], json!([-1.23, 4.56]));
    }

    #[test]
    fn review_design_passes_on_every_issue_the_person_sees_notes_too() {
        let mut s = Studio::with_file(None, None);
        // A small square under a big one sewn after it: covered, a note.
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="40mm" height="40mm" viewBox="0 0 40 40">
            <rect id="Under" x="10" y="10" width="10" height="10" fill="#c0392b"/>
            <rect id="Over" x="0" y="0" width="40" height="40" fill="#2f5d3a"/></svg>"##;
        ok(s.run_tool("add_svg", &json!({ "svg": svg, "replace": true })));
        let r = s.run_tool("review_design", &json!({}));
        let v: Value = serde_json::from_str(&text(&r)).unwrap();
        let problems = v["problems"].as_array().unwrap();
        assert_eq!(problems.len(), s.ed.issues.len(), "all of them: {v}");
        assert!(
            problems
                .iter()
                .any(|x| x["level"] == "note" && x["object"] == "Under"),
            "{v}"
        );
        let findings = v["findings"].to_string();
        assert!(findings.contains("Issues button"), "{findings}");
        assert!(!findings.contains("Nothing to fix"), "{findings}");
    }

    #[test]
    fn review_design_says_what_document_settings_would_save_without_setting_them() {
        let mut s = Studio::with_file(None, None);
        // Two red lines end to end, 2 mm apart: a trim, unless short gaps
        // are sewn across.
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="40mm" height="20mm" viewBox="0 0 40 20">
            <path id="One" d="M2 10 L12 10" fill="none" stroke="#c0392b" stroke-width="0.4"/>
            <path id="Two" d="M14 10 L24 10" fill="none" stroke="#c0392b" stroke-width="0.4"/></svg>"##;
        ok(s.run_tool("add_svg", &json!({ "svg": svg, "replace": true })));
        ok(s.run_tool("set_document", &json!({ "connect_mm": 0 })));
        let before = s.ed.doc.settings.clone();
        let v: Value =
            serde_json::from_str(&text(&s.run_tool("review_design", &json!({})))).unwrap();
        let trims = v["cost"]["trims"].as_u64().unwrap();
        assert!(trims >= 1, "{v}");
        let ifs = v["what_ifs"].as_array().unwrap();
        let three = ifs
            .iter()
            .find(|w| w["change"] == "Connect 3 mm")
            .unwrap_or_else(|| panic!("{v}"));
        assert!(three["saves"].as_u64().unwrap() >= 1);
        assert_eq!(three["set_document"]["connect_mm"], 3.0);
        assert!(
            v["findings"].to_string().contains("person's to choose"),
            "{v}"
        );
        // Tried on copies: the design is as it was.
        assert_eq!(s.ed.doc.settings.connect_mm, before.connect_mm);
        assert_eq!(s.ed.doc.settings.over_sewn, before.over_sewn);
        assert_eq!(s.ed.design.trim_count() as u64, trims);
    }

    #[test]
    fn review_design_finds_specks_left_by_a_trace_and_lines_across_the_ground() {
        let mut s = Studio::with_file(None, None);
        // A ground with a flower on it; a speck sewn as a loop inside the
        // flower, another in a hole the trace left in it, a line across
        // the bare ground, and an eye drawn as a stroke (a detail, kept).
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="90mm" height="70mm" viewBox="0 0 90 70">
            <rect id="Ground" x="5" y="5" width="80" height="60" fill="#173da5"/>
            <path id="Flower" d="M15 15 H45 V40 H15 Z M33 20 H38 V25 H33 Z" fill="#f47b20" fill-rule="evenodd"/>
            <rect id="Leaf" x="55" y="40" width="12" height="8" fill="#67962b"/>
            <rect id="Stem" x="60" y="15" width="3" height="20" fill="#67962b"/>
            <circle id="Speck_run" cx="22" cy="30" r="1.5" fill="#1f3655"/>
            <rect id="Hole_run" x="33" y="20" width="5" height="5" fill="#1f3655"/>
            <path id="Road" d="M50 58 L82 52" fill="none" stroke="#0b3d91" stroke-width="0.3"/>
            <path id="Eye" d="M24 20 L28 20" fill="none" stroke="#1f3655" stroke-width="0.3"/></svg>"##;
        ok(s.run_tool("add_svg", &json!({ "svg": svg, "replace": true })));
        let v: Value =
            serde_json::from_str(&text(&s.run_tool("review_design", &json!({})))).unwrap();
        let names = |k: &str| -> Vec<String> {
            v[k].as_array()
                .unwrap()
                .iter()
                .map(|x| x["object"].as_str().unwrap().to_string())
                .collect()
        };
        let stray = names("stray_loops");
        assert!(stray.iter().any(|n| n.starts_with("Speck")), "{v}");
        assert!(stray.iter().any(|n| n.starts_with("Hole")), "{v}");
        assert!(!stray.iter().any(|n| n.starts_with("Eye")), "{v}");
        let lines = names("lines_on_ground");
        assert!(lines.iter().any(|n| n.starts_with("Road")), "{v}");
        assert!(!lines.iter().any(|n| n.starts_with("Eye")), "on the flower: {v}");
    }

    #[test]
    fn an_applique_reports_the_cover_position_it_is_sewn_at() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="60mm" viewBox="0 0 60 60"><rect id="patch_applique" x="10" y="10" width="40" height="40" fill="#336699"/></svg>"##;
        let mut s = Studio::with_file(None, None);
        s.set_document(zigzag::document::Document::from_svg(svg, "t", None).unwrap());
        assert_eq!(s.object_json(0)["settings"]["satin_position_pct"], json!(50.0));
        ok(s.run_tool("set_object", &json!({ "object": 0, "satin_position_pct": 40 })));
        assert_eq!(s.object_json(0)["settings"]["satin_position_pct"], json!(40.0));
        // (Past what still covers the raw edge: held to it.)
        ok(s.run_tool("set_object", &json!({ "object": 0, "satin_position_pct": 0 })));
        assert_eq!(s.object_json(0)["settings"]["satin_position_pct"], json!(25.0));
    }

    #[test]
    fn satin_position_is_set_clamped_and_reported() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="30mm" viewBox="0 0 60 30"><path id="stem_satin" d="M5 15 L55 15" fill="none" stroke="#206020" stroke-width="2"/></svg>"##;
        let mut s = Studio::with_file(None, None);
        s.set_document(zigzag::document::Document::from_svg(svg, "t", None).unwrap());
        assert_eq!(s.object_json(0)["settings"]["satin_position_pct"], json!(50.0));
        ok(s.run_tool("set_object", &json!({ "object": 0, "satin_position_pct": 100 })));
        assert_eq!(s.ed.doc.shapes[0].params.satin_position, Some(100.0));
        assert_eq!(s.object_json(0)["settings"]["satin_position_pct"], json!(100.0));
        ok(s.run_tool("set_object", &json!({ "object": 0, "satin_position_pct": 150 })));
        assert_eq!(s.ed.doc.shapes[0].params.satin_position, Some(100.0));
        ok(s.run_tool("set_object", &json!({ "object": 0, "satin_position_pct": -5 })));
        assert_eq!(s.ed.doc.shapes[0].params.satin_position, Some(0.0));
        ok(s.run_tool("set_object", &json!({ "object": 0, "satin_position_pct": null })));
        assert_eq!(s.ed.doc.shapes[0].params.satin_position, None);
    }

    #[test]
    fn underlay_inset_is_set_clamped_and_reported() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="30mm" viewBox="0 0 60 30">
            <rect id="leaf" x="5" y="5" width="20" height="20" fill="#206020"/>
        </svg>"##;
        let mut s = Studio::with_file(None, None);
        s.set_document(zigzag::document::Document::from_svg(svg, "t", None).unwrap());
        assert_eq!(s.object_json(0)["settings"]["underlay_inset_mm"], json!(0.4));
        ok(s.run_tool("set_object", &json!({ "object": 0, "underlay_inset_mm": 0.8 })));
        assert_eq!(s.ed.doc.shapes[0].params.underlay_inset, Some(0.8));
        assert_eq!(s.object_json(0)["settings"]["underlay_inset_mm"], json!(0.8));
        ok(s.run_tool("set_object", &json!({ "object": 0, "underlay_inset_mm": 9 })));
        assert_eq!(s.ed.doc.shapes[0].params.underlay_inset, Some(3.0));
        ok(s.run_tool("set_object", &json!({ "object": 0, "underlay_inset_mm": null })));
        assert_eq!(s.ed.doc.shapes[0].params.underlay_inset, None);
        let gap = s.ed.doc.settings.fabric().fill_underlay_spacing;
        for (value, expected) in [(json!(1.8), 1.8), (json!(0), 0.5), (json!(null), gap)] {
            ok(s.run_tool("set_object", &json!({ "object": 0, "underlay_spacing_mm": value })));
            assert_eq!(s.object_json(0)["settings"]["underlay_spacing_mm"], json!(expected));
        }
        assert_eq!(s.ed.doc.shapes[0].params.underlay_spacing, None);
        for (value, expected) in [(json!(4.5), 4.5), (json!(0), 1.0), (json!(20), 7.0), (json!(null), 3.0)] {
            ok(s.run_tool("set_object", &json!({ "object": 0, "underlay_length_mm": value })));
            assert_eq!(s.object_json(0)["settings"]["underlay_length_mm"], json!(expected));
        }
        assert_eq!(s.ed.doc.shapes[0].params.underlay_len, None);
        for (value, expected) in [(json!(45), 45.0), (json!(-180), -90.0), (json!(180), 90.0), (json!(null), 90.0)] {
            ok(s.run_tool("set_object", &json!({ "object": 0, "underlay_angle_deg": value })));
            assert_eq!(s.object_json(0)["settings"]["underlay_angle_deg"], json!(expected));
        }
        assert_eq!(s.ed.doc.shapes[0].params.underlay_angle, None);
    }

    #[test]
    fn underlay_settings_report_only_active_passes_and_keep_automatic_lengths() {
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="40mm" height="30mm" viewBox="0 0 40 30">
            <rect id="leaf_fill_fu=walk+rows" x="5" y="5" width="20" height="20"/>
            <path id="stem_satin_ul=zigzag" d="M30 5V25" stroke="black" stroke-width="2" fill="none"/>
        </svg>"#;
        let mut s = Studio::with_file(None, None);
        s.set_document(zigzag::document::Document::from_svg(svg, "t", None).unwrap());
        let fill = |s: &Studio| s.object_json(0)["settings"].clone();
        let auto = fill(&s);
        assert_eq!(auto["underlay_length_auto"], true);
        assert_eq!(auto.get("underlay_length_mm"), Some(&Value::Null));
        assert_eq!(auto["underlay_lengths_mm"], json!({"walk": 2., "rows": 3.}));
        ok(s.run_tool("set_object", &json!({"object": 0, "underlay_length_mm": 3})));
        assert_eq!(fill(&s)["underlay_lengths_mm"], json!({"walk": 3., "rows": 3.}));
        assert_eq!(fill(&s)["underlay_length_auto"], false);
        ok(s.run_tool("set_object", &json!({"object": 0, "underlay_length_mm": auto["underlay_length_mm"]})));
        assert_eq!(fill(&s), auto);
        ok(s.run_tool("set_object", &json!({"object": 0, "fill_underlay": ["walk"]})));
        assert_eq!(fill(&s)["underlay_length_mm"], 2.);
        assert!(fill(&s).get("underlay_angle_deg").is_none());
        ok(s.run_tool("set_object", &json!({"object": 0, "underlay": false})));
        assert!(fill(&s).get("underlay_length_mm").is_none());
        assert!(s.object_json(1)["settings"].get("underlay_length_mm").is_none());
        ok(s.run_tool("set_object", &json!({"object": 1, "satin_underlay": ["center"]})));
        assert_eq!(s.object_json(1)["settings"]["underlay_length_mm"], 2.5);
    }

    #[test]
    fn a_fills_underlay_is_set_and_reviewed() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="30mm" viewBox="0 0 60 30">
            <rect id="leaf" x="5" y="5" width="20" height="20" fill="#206020"/>
        </svg>"##;
        let mut s = Studio::with_file(None, None);
        s.set_document(zigzag::document::Document::from_svg(svg, "t", None).unwrap());
        let said = |s: &Studio| {
            let set = s.object_json(0)["settings"].clone();
            (set["underlay"].clone(), set["fill_underlay"].clone(), set["fill_underlay_auto"].clone())
        };
        assert_eq!(said(&s), (json!(true), json!(["rows"]), json!(true)));
        for passes in [json!(["walk"]), json!(["walk", "rows"]), json!([])] {
            ok(s.run_tool("set_object", &json!({ "object": 0, "fill_underlay": passes })));
            let some = passes.as_array().is_some_and(|a| !a.is_empty());
            assert_eq!(said(&s), (json!(some), passes.clone(), json!(false)));
            let (off, ..) = s.sewing_basics();
            assert_eq!(off.is_empty(), some, "{passes}: {off:?}");
            if let Some(fix) = off.first().map(|o| o["fix"].clone()) {
                assert_eq!(fix, json!({ "underlay": true, "fill_underlay": "auto" }));
            }
        }
        assert!(s.run_tool("set_object", &json!({ "object": 0, "fill_underlay": ["zigzag"] })).is_error);
        ok(s.run_tool("set_object", &json!({ "object": 0, "fill_underlay": "auto" })));
        assert_eq!(said(&s).2, json!(true));
    }

    #[test]
    fn the_agent_links_a_texts_letters() {
        let mut s = Studio::with_file(None, None);
        ok(s.run_tool("add_text", &json!({ "text": "success", "font": "Oswald", "size_mm": 20.0, "link": "jump" })));
        let t = (0..s.ed.doc.shapes.len()).find(|&i| s.ed.doc.lettering(i).is_some()).unwrap();
        assert_eq!(s.ed.doc.lettering(t).unwrap().link, Some((zigzag::params::Link::Jump, 3.0)));
        ok(s.run_tool("edit_text", &json!({ "object": t, "link_mm": 2.0 })));
        assert_eq!(s.ed.doc.lettering(t).unwrap().link, Some((zigzag::params::Link::Jump, 2.0)));
        let d: Value = serde_json::from_str(&text(&s.run_tool("get_design", &json!({})))).unwrap();
        let got = d["objects"].as_array().unwrap().iter().find_map(|o| o.get("lettering").filter(|l| !l.is_null())).cloned().unwrap();
        assert_eq!((got["link"].clone(), got["link_mm"].clone()), (json!("jump"), json!(2.0)));
        ok(s.run_tool("edit_text", &json!({ "object": t, "link": "off" })));
        assert_eq!(s.ed.doc.lettering(t).unwrap().link, None);
        assert!(s.run_tool("edit_text", &json!({ "object": t, "link": "always" })).is_error);
    }

    #[test]
    fn review_design_finds_empty_outlines_border_order_small_text_and_underlay() {
        let mut s = Studio::with_file(None, None);
        // A patch: a ground, a blank ring and an empty-looking square sewn
        // round their edge (the square has a fill of its size under it), a
        // wide satin with only a center walk, and a 2 mm border sewn first.
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="90mm" height="70mm" viewBox="0 0 90 70">
            <rect id="Edge_satin_w=2" x="5" y="5" width="80" height="60" rx="6" fill="none" stroke="#76ced2" stroke-width="2"/>
            <rect id="Ground" x="6" y="6" width="78" height="58" fill="#173da5"/>
            <circle id="Wheel_run" cx="25" cy="25" r="8" fill="#feba35"/>
            <rect id="Box" x="45" y="15" width="14" height="14" fill="#f47b20"/>
            <rect id="Box_line_run" x="45" y="15" width="14" height="14" fill="#1f3655"/>
            <rect id="Bar_satin_ul=center" x="15" y="44" width="40" height="6" fill="#fff1d0"/></svg>"##;
        ok(s.run_tool("add_svg", &json!({ "svg": svg, "replace": true })));
        ok(s.run_tool("add_text", &json!({ "text": "hi", "size_mm": 3.0 })));
        let review = |s: &mut Studio| -> Value {
            serde_json::from_str(&text(&s.run_tool("review_design", &json!({})))).unwrap()
        };
        let has = |v: &Value, k: &str, n: &str| {
            v[k].as_array()
                .unwrap()
                .iter()
                .any(|x| x["object"].as_str().unwrap().starts_with(n))
        };
        let v = review(&mut s);
        assert!(has(&v, "outline_only", "Wheel"), "{v}");
        assert!(!has(&v, "outline_only", "Box"), "a fill sits under it: {v}");
        assert!(has(&v, "underlay_mismatch", "Bar"), "{v}");
        assert!(v["small_lettering"].as_array().unwrap().len() == 1, "{v}");
        let b = &v["patch_border"];
        assert!(b["object"].as_str().unwrap().starts_with("Edge"), "{v}");
        assert_eq!(b["sewn_last"], false, "{v}");
        assert!(b["why"].as_str().unwrap().contains("2.5 mm"), "{v}");

        // Fixed as the review says: nothing left to report.
        let last = s.ed.doc.shapes.len() - 1;
        ok(s.run_tool("move_object", &json!({ "object": b["object"], "to": last })));
        ok(s.run_tool("set_object", &json!({ "object": b["object"], "width_mm": 4.0 })));
        ok(s.run_tool("set_object", &json!({ "object": "Bar_satin_ul=center", "satin_underlay": "auto" })));
        let t = (0..s.ed.doc.shapes.len()).find(|&i| s.ed.doc.lettering(i).is_some()).unwrap();
        ok(s.run_tool("edit_text", &json!({ "object": t, "size_mm": 8.0 })));
        let v = review(&mut s);
        assert!(v["patch_border"].is_null(), "{v}");
        assert!(v["underlay_mismatch"].as_array().unwrap().is_empty(), "{v}");
        assert!(v["small_lettering"].as_array().unwrap().is_empty(), "{v}");
    }

    #[test]
    fn review_design_puts_underlay_spacing_and_direction_first() {
        let mut s = Studio::with_file(None, None);
        // A patch ground with no underlay and open rows, two pieces on it at
        // its angle (one open too), a satin bar with no underlay, and Sew
        // over fill on: what an embroiderer sent back about a design.
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="80mm" height="60mm" viewBox="0 0 80 60">
            <rect id="Ground_fill_a=0_s=0.42_u=0" x="5" y="5" width="70" height="50" fill="#173da5"/>
            <rect id="Leaf_fill" x="12" y="12" width="20" height="12" fill="#67962b"/>
            <rect id="Bag_fill_s=0.4_u=0" x="40" y="12" width="14" height="14" fill="#feba35"/>
            <rect id="Bar_satin_ul=none" x="12" y="40" width="40" height="4" fill="#fff1d0"/></svg>"##;
        ok(s.run_tool("add_svg", &json!({ "svg": svg, "replace": true })));
        ok(s.run_tool("set_document", &json!({ "over_sewn": true })));
        let review = |s: &mut Studio| -> Value {
            serde_json::from_str(&text(&s.run_tool("review_design", &json!({})))).unwrap()
        };
        let names = |v: &Value, k: &str| -> Vec<String> {
            v[k].as_array()
                .unwrap()
                .iter()
                .map(|x| x["object"].as_str().unwrap().to_string())
                .collect()
        };
        let v = review(&mut s);
        let off = names(&v, "underlay_off");
        assert!(off.iter().any(|n| n.starts_with("Ground")), "{v}");
        assert!(off.iter().any(|n| n.starts_with("Bag")), "{v}");
        assert!(off.iter().any(|n| n.starts_with("Bar")), "{v}");
        assert!(!off.iter().any(|n| n.starts_with("Leaf")), "{v}");
        let open = names(&v, "too_open");
        assert!(open.iter().any(|n| n.starts_with("Ground")) && open.iter().any(|n| n.starts_with("Bag")), "{v}");
        let same = names(&v, "same_direction");
        assert!(same.iter().any(|n| n.starts_with("Leaf")) && same.iter().any(|n| n.starts_with("Bag")), "{v}");
        let findings = v["findings"].as_array().unwrap();
        assert!(findings[0].as_str().unwrap().contains("underlay"), "{v}");
        assert!(v["findings"].to_string().contains("You turned Sew over fill on"), "{v}");

        // Taken: each fix as the review gives it, and nothing left to say.
        for (k, fix) in [("underlay_off", "fix"), ("too_open", "fix")] {
            for x in v[k].as_array().unwrap() {
                let mut args = x[fix].clone();
                args["object"] = x["object"].clone();
                ok(s.run_tool("set_object", &args));
            }
        }
        for x in v["same_direction"].as_array().unwrap() {
            ok(s.run_tool("set_object", &json!({ "object": x["object"], "angle": x["suggest"] })));
        }
        ok(s.run_tool("set_document", &json!({ "over_sewn": false })));
        let v = review(&mut s);
        for k in ["underlay_off", "too_open", "same_direction"] {
            assert!(v[k].as_array().unwrap().is_empty(), "{k}: {v}");
        }
        assert!(!v["findings"].to_string().contains("Sew over fill"), "{v}");
    }

    #[test]
    fn review_design_suggests_satin_for_bands_and_angles_for_flow_and_dimension() {
        let mut s = Studio::with_file(None, None);
        // A band 2 mm wide (and a diagonal one), a broad square, an arm
        // 30 mm long tilted 30° down, and two touching plates at one angle.
        let (c, sn) = (30f64.to_radians().cos(), 30f64.to_radians().sin());
        let arm = |u: f64, v: f64| (10.0 + u * c - v * sn, 50.0 + u * sn + v * c);
        let pts: Vec<String> = [(0.0, -4.0), (30.0, -4.0), (30.0, 4.0), (0.0, 4.0)]
            .iter()
            .map(|&(u, v)| {
                let (x, y) = arm(u, v);
                format!("{x:.2},{y:.2}")
            })
            .collect();
        let svg = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="80mm" viewBox="0 0 100 80">
            <rect id="Band" x="2" y="2" width="30" height="2" fill="#2584bb"/>
            <path id="Slant" d="M5 30 L25 10 L26.5 11.5 L6.5 31.5 Z" fill="#2584bb"/>
            <rect id="Block" x="35" y="10" width="20" height="20" fill="#2584bb"/>
            <polygon id="Arm" points="{}" fill="#2584bb"/>
            <rect id="Plate" x="60" y="40" width="12" height="12" fill="#0b3d91"/>
            <rect id="Rivet" x="72" y="44" width="5" height="5" fill="#a8deeb"/></svg>"##,
            pts.join(" ")
        );
        ok(s.run_tool("add_svg", &json!({ "svg": svg, "replace": true })));
        let v: Value =
            serde_json::from_str(&text(&s.run_tool("review_design", &json!({})))).unwrap();
        let suggested: Vec<&str> = v["stitch_types"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|t| t["suggest"] == "satin")
            .map(|t| t["object"].as_str().unwrap())
            .collect();
        assert!(
            suggested.contains(&"Band") && suggested.contains(&"Slant"),
            "{v}"
        );
        assert!(
            !suggested.contains(&"Block") && !suggested.contains(&"Arm"),
            "broad pieces stay fill: {v}"
        );
        let angle = |name: &str| {
            v["fill_angles"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["object"] == name)
                .cloned()
        };
        // Flow: the arm's rows along its length.
        let a = angle("Arm").unwrap_or_else(|| panic!("{v}"));
        assert!((a["suggest"].as_f64().unwrap() - 30.0).abs() <= 2.0, "{a}");
        assert!(a["why"].as_str().unwrap().starts_with("flow"));
        // Dimension: the smaller of the touching plates turned away.
        let r = angle("Rivet").unwrap_or_else(|| panic!("{v}"));
        assert_eq!(r["suggest"].as_f64().unwrap().abs(), 45.0, "{r}");
        assert!(r["why"].as_str().unwrap().contains("Plate"), "{r}");
        assert!(angle("Plate").is_none() && angle("Block").is_none(), "{v}");
        // Taken: no longer suggested.
        ok(s.run_tool(
            "set_object",
            &json!({ "object": "Arm", "angle": a["suggest"] }),
        ));
        let v: Value =
            serde_json::from_str(&text(&s.run_tool("review_design", &json!({})))).unwrap();
        assert!(!v["fill_angles"].to_string().contains("Arm"), "{v}");
    }

    #[test]
    fn a_shape_with_one_subpath_is_edited_without_naming_it() {
        // As an agent sent it: a batch reordering, then moving a nose's
        // points without saying `subpath` (it has only the one).
        let mut s = Studio::with_file(None, None);
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 40">
            <rect id="Body" x="0" y="0" width="30" height="20" fill="#a86"/>
            <path id="Nose" fill="#321" d="M20 20 L26 20 L26 25 L20 25 Z"/></svg>"##;
        ok(s.run_tool("add_svg", &json!({ "svg": svg, "replace": true })));
        let before = ok(s.run_tool("get_path", &json!({ "object": "Nose" })));
        let x0 = before["subpaths"][0]["points"][0]["at_mm"][0]
            .as_f64()
            .unwrap();
        let r = ok(s.run_tool(
            "batch",
            &json!({ "terse": true, "steps": [
                { "tool": "move_object", "arguments": { "object": "Nose", "to": 0 } },
                { "tool": "edit_path", "arguments": { "object": "Nose", "edits": [
                    { "op": "move", "point": 1, "by_mm": [-0.5, 0] },
                    { "op": "move", "point": 3, "by_mm": [-0.4, 0] }
                ] } }
            ] }),
        ));
        assert_eq!(r["ok"], true, "{r}");
        let after = ok(s.run_tool("get_path", &json!({ "object": "Nose" })));
        let x1 = after["subpaths"][0]["points"][0]["at_mm"][0]
            .as_f64()
            .unwrap();
        assert!((x1 - (x0 - 0.5)).abs() < 0.01, "{x0} → {x1}");
    }

    #[test]
    fn an_agent_measures_stitching_before_and_after_a_change() {
        let mut s = Studio::with_file(None, None);
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 40"><path id="H_satin" fill="#123456" d="M10 10 L13 10 L13 19 L27 19 L27 10 L30 10 L30 30 L27 30 L27 21 L13 21 L13 30 L10 30 Z"/></svg>"##;
        ok(s.run_tool("add_svg", &json!({ "svg": svg, "width_mm": 20.0 })));
        // A clean H: one piece of thread, nothing outside it, nothing bare
        // to speak of.
        let was = ok(s.run_tool("measure_stitching", &json!({})));
        assert_eq!(was["objects"], json!([0]));
        assert_eq!(was["measures"]["trims"], 0);
        assert_eq!(was["measures"]["stitches_outside"], 0);
        assert_eq!(was["measures"]["filled_parts"], 0);
        assert!(was["measures"]["bare_mm2"].is_number());
        // The same again: the same.
        let again = ok(s.run_tool(
            "measure_stitching",
            &json!({ "objects": 0, "before": was["measures"] }),
        ));
        assert_eq!(again["compared"]["verdict"], "same", "{again}");
        // A change that makes it worse (stitches leaning hard) is said to
        // be, and which measure says so.
        ok(s.run_tool("set_object", &json!({ "object": 0, "lean": 45 })));
        let leant = ok(s.run_tool(
            "measure_stitching",
            &json!({ "objects": 0, "before": was["measures"] }),
        ));
        assert_eq!(leant["compared"]["verdict"], "worse", "{leant}");
        assert!(!leant["compared"]["worse"].as_array().unwrap().is_empty());
        // And putting it back, better than that.
        ok(s.run_tool("set_object", &json!({ "object": 0, "lean": null })));
        let back = ok(s.run_tool(
            "measure_stitching",
            &json!({ "objects": 0, "before": leant["measures"] }),
        ));
        assert_eq!(back["compared"]["verdict"], "better", "{back}");
        assert_eq!(back["measures"], was["measures"]);
        // Broken into columns, there's no outline to hold them to unless
        // one is kept: a copy of the shape, not sewn.
        ok(s.run_tool(
            "add_svg",
            &json!({ "svg": svg.replace("H_satin", "kept_skip"), "width_mm": 20.0 }),
        ));
        assert!(
            s.run_tool("measure_stitching", &json!({ "objects": 1 }))
                .is_error,
            "not a satin"
        );
        // With a satin, it's measured and the other is said to be left out.
        let mixed = ok(s.run_tool("measure_stitching", &json!({ "objects": [0, 1] })));
        assert_eq!(mixed["objects"], json!([0]), "{mixed}");
        assert_eq!(
            mixed["not_measured"]["objects"].as_array().unwrap().len(),
            1,
            "{mixed}"
        );
        let made = ok(s.run_tool("break_into_columns", &json!({ "objects": 0 })));
        let cols: Vec<Value> = made["made"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| o["index"].clone())
            .collect();
        let loose = ok(s.run_tool("measure_stitching", &json!({ "objects": cols })));
        assert!(loose["measures"]["stitches_outside"].is_null(), "{loose}");
        assert!(loose["note"].is_string());
        let kept = s.ed.doc.shapes.len() - 1;
        let held = ok(s.run_tool(
            "measure_stitching",
            &json!({ "objects": cols, "within": kept }),
        ));
        assert!(held["measures"]["stitches_outside"].is_number(), "{held}");
        assert!(held["measures"]["bare_mm2"].is_number(), "{held}");
        assert_eq!(held["columns"], cols.len());
    }

    #[test]
    fn an_agent_makes_text_outlines_to_break_it_into_columns() {
        let mut s = Studio::with_file(None, None);
        ok(s.run_tool("add_text", &json!({ "text": "HI", "size_mm": 15.0 })));
        ok(s.run_tool("set_object", &json!({ "object": 0, "kind": "satin" })));
        // Text is text: its points aren't to be had, nor its columns.
        assert!(s.run_tool("get_path", &json!({ "object": 0 })).is_error);
        assert!(
            s.run_tool(
                "edit_path",
                &json!({ "object": 0, "edits": [{ "op": "delete", "subpath": 1, "point": 1 }] })
            )
            .is_error
        );
        assert!(
            s.run_tool("break_into_columns", &json!({ "objects": 0 }))
                .is_error
        );
        let r = ok(s.run_tool("create_outlines", &json!({ "objects": 0 })));
        assert_eq!(r["made"].as_array().unwrap().len(), 1);
        assert!(s.ed.doc.lettering(0).is_none(), "a shape now");
        assert_eq!(s.ed.doc.shapes[0].params.kind, Some(Kind::Satin));
        assert!(
            ok(s.run_tool("get_path", &json!({ "object": 0 })))["subpaths"]
                .as_array()
                .unwrap()
                .len()
                >= 2
        );
        // (A shape isn't made outlines again.)
        assert!(
            s.run_tool("create_outlines", &json!({ "objects": 0 }))
                .is_error
        );
        let r = ok(s.run_tool("break_into_columns", &json!({ "objects": 0 })));
        assert!(r["made"].as_array().unwrap().len() >= 3, "{r}");
    }

    #[test]
    fn overlapping_strokes_arent_offered_to_agents() {
        let mut s = Studio::with_file(None, None);
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 40"><path id="H_satin" fill="#123456" d="M10 10 L13 10 L13 19 L27 19 L27 10 L30 10 L30 30 L27 30 L27 21 L13 21 L13 30 L10 30 Z"/></svg>"##;
        ok(s.run_tool("add_svg", &json!({ "svg": svg, "width_mm": 20.0 })));
        let r = ok(s.run_tool("set_object", &json!({ "object": 0, "kind": "satin" })));
        assert!(
            r["settings"].get("overlap").is_none(),
            "not a setting to see"
        );
        assert!(
            s.run_tool("set_object", &json!({ "object": 0, "overlap": true }))
                .is_error
        );
        assert_eq!(s.ed.doc.shapes[0].params.overlap, None);
        // (A file that has them says so.)
        s.ed.doc.shapes[0].params.overlap = Some(true);
        let d = ok(s.run_tool("get_design", &json!({})));
        assert_eq!(d["objects"][0]["settings"]["overlap"], true);
    }

    #[test]
    fn export_can_write_which_object_each_stitch_is_for() {
        let mut s = Studio::with_file(None, None);
        ok(s.run_tool("add_svg", &json!({ "svg": BADGE, "width_mm": 50.0 })));
        let dir = std::env::temp_dir().join(format!("zigzag-objects-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let out = dir.join("badge.exp");
        let map = dir.join("badge.exp.objects.json");
        let r = s.run_tool(
            "export",
            &json!({ "format": "exp", "path": out.to_str().unwrap() }),
        );
        assert!(!r.is_error && !map.exists(), "not unless asked");
        let r = s.run_tool(
            "export",
            &json!({ "format": "exp", "path": out.to_str().unwrap(), "objects": true }),
        );
        assert!(!r.is_error, "{}", text(&r));
        assert!(text(&r).contains("badge.exp.objects.json"));
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&map).unwrap()).unwrap();
        assert_eq!(v["file"], "badge.exp");
        let names: Vec<String> = v["objects"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| o["name"].as_str().unwrap().to_string())
            .collect();
        assert!(names.iter().any(|n| n.contains("bar")), "{names:?}");
        assert!(v["ranges"].as_array().unwrap().len() >= names.len());
        // The Skitch's stream has no such map: the file is written, and
        // the answer says the map wasn't.
        let pen = dir.join("badge.pen");
        let r = s.run_tool(
            "export",
            &json!({ "format": "pen", "path": pen.to_str().unwrap(), "objects": true }),
        );
        assert!(r.is_error && pen.exists(), "{}", text(&r));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn export_template_writes_a_pdf() {
        let mut s = Studio::with_file(None, None);
        ok(s.run_tool("add_svg", &json!({ "svg": BADGE, "width_mm": 50.0 })));
        let dir = std::env::temp_dir().join(format!("zigzag-pdf-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let out = dir.join("t.pdf");
        let r = s.run_tool("export", &json!({ "path": out.to_str().unwrap() }));
        assert!(!r.is_error, "{}", text(&r));
        let said = text(&r);
        for want in [out.to_str().unwrap(), "mm", "margin 2 mm", "contour", "in color"] {
            assert!(said.contains(want), "{want}: {said}");
        }
        assert!(std::fs::read(&out).unwrap().starts_with(b"%PDF-"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn export_template_takes_its_options() {
        let mut s = Studio::with_file(None, None);
        ok(s.run_tool("add_svg", &json!({ "svg": BADGE, "width_mm": 50.0 })));
        let dir = std::env::temp_dir().join(format!("zigzag-pdf-opts-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let out = dir.join("t.pdf");
        let r = s.run_tool(
            "export",
            &json!({ "format": "template", "path": out.to_str().unwrap(), "outline": "rectangle", "margin_mm": 4, "paper": "letter", "colors": false }),
        );
        assert!(!r.is_error, "{}", text(&r));
        let said = text(&r);
        for want in ["rectangle", "margin 4 mm", "Letter", "black and white"] {
            assert!(said.contains(want), "{want}: {said}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn export_template_refuses_bad_input() {
        let mut s = Studio::with_file(None, None);
        let dir = std::env::temp_dir().join(format!("zigzag-pdf-bad-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let out = dir.join("t.pdf");
        let go = |s: &mut Studio, a: Value| s.run_tool("export", &a);
        let p = out.to_str().unwrap();
        // Nothing to print.
        let r = go(&mut s, json!({ "path": p }));
        assert!(r.is_error && text(&r).contains("nothing to print"), "{}", text(&r));
        ok(s.run_tool("add_svg", &json!({ "svg": BADGE, "width_mm": 50.0 })));
        let r = go(&mut s, json!({ "path": p, "margin_mm": 11 }));
        assert!(r.is_error && text(&r).contains("between 0 and 10"), "{}", text(&r));
        let r = go(&mut s, json!({ "path": p, "outline": "circle" }));
        assert!(r.is_error && text(&r).contains("outline"), "{}", text(&r));
        let r = go(&mut s, json!({ "path": p, "paper": "a3" }));
        assert!(r.is_error && text(&r).contains("paper"), "{}", text(&r));
        // Present but not a string: refused, not the default.
        let r = go(&mut s, json!({ "path": p, "outline": 5 }));
        assert!(r.is_error && text(&r).contains("outline"), "{}", text(&r));
        let r = go(&mut s, json!({ "path": p, "paper": 5 }));
        assert!(r.is_error && text(&r).contains("paper"), "{}", text(&r));
        let r = go(&mut s, json!({ "path": p, "colors": "yes" }));
        assert!(r.is_error && text(&r).contains("colors"), "{}", text(&r));
        let png = dir.join("t.png");
        let r = go(&mut s, json!({ "format": "template", "path": png.to_str().unwrap() }));
        assert!(r.is_error && text(&r).contains("must end in .pdf"), "{}", text(&r));
        assert!(!out.exists() && !png.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn agents_can_choose_a_standard_hoop_or_give_any_size() {
        let mut s = Studio::with_file(None, None);
        let hoop =
            |s: &mut Studio| ok(s.run_tool("get_design", &json!({})))["document"]["hoop"].clone();
        assert_eq!(hoop(&mut s)["id"], "100x100");
        ok(s.run_tool("set_document", &json!({ "hoop": "200x300" })));
        let h = hoop(&mut s);
        assert_eq!(h["name"], "8×12 in (200 × 300 mm)");
        assert_eq!(
            (h["width_mm"].as_f64(), h["height_mm"].as_f64()),
            (Some(200.0), Some(300.0))
        );
        // A frame that isn't in the list.
        ok(s.run_tool("set_document", &json!({ "hoop": "150x220.5" })));
        let h = hoop(&mut s);
        assert_eq!(h["id"], "150x220.5");
        assert_eq!(h["name"], "Custom · 150 × 220.5 mm");
        for bad in ["huge", "5x100", "100x5000", "100"] {
            let r = s.run_tool("set_document", &json!({ "hoop": bad }));
            assert!(
                r.is_error && text(&r).contains("130x180"),
                "{bad}: {}",
                text(&r)
            );
        }
        assert_eq!(s.hoop_dims(), (150.0, 220.5));
    }

    #[test]
    fn reference_privacy_agent_svg_excludes_local_sources() {
        let mut s = Studio::with_file(None, None);
        let source = "data:image/png;base64,PRIVATE_IMAGE";
        s.set_document(zigzag::document::Document::from_svg(&format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100"><image width="20" height="20" href="{source}"/><rect width="10" height="10"/></svg>"#), "test", None).unwrap());
        let svg = text(&s.run_tool("get_svg", &json!({})));
        assert!(!svg.contains(source));
        assert!(!svg.contains("<image"));
        assert!(s.ed.doc.to_svg().unwrap().contains(source));
    }

    #[test]
    fn agents_can_lay_out_objects() {
        let mut s = Studio::with_file(None, None);
        ok(s.run_tool(
            "add_svg",
            &json!({ "svg": BADGE, "width_mm": 50.0, "replace": true }),
        ));
        let r = ok(s.run_tool(
            "transform_objects",
            &json!({ "objects": "bar", "width_mm": 20.0, "move_to_mm": [0, 30], "rotate_deg": 90 }),
        ));
        let bar = &r["objects"][0];
        assert!(
            (bar["size_mm"][1].as_f64().unwrap() - 20.0).abs() < 0.2,
            "{bar}"
        );
        assert!(
            (bar["center_mm"][1].as_f64().unwrap() - 30.0).abs() < 0.2,
            "{bar}"
        );
        let r = ok(s.run_tool(
            "duplicate_objects",
            &json!({ "objects": ["bar", "stitchline"], "offset_mm": [5, 0] }),
        ));
        assert_eq!(r["added"].as_array().unwrap().len(), 2);
        assert_eq!(s.ed.doc.shapes.len(), 6);
        let svg = text(&s.run_tool("get_svg", &json!({})));
        assert!(svg.contains("transform=\"matrix("));

        let t = ok(s.run_tool(
            "add_text",
            &json!({ "text": "ALPINE", "size_mm": 6, "arc_mm": 20, "y_mm": -15 }),
        ));
        assert_eq!(t["lettering"]["text"], "ALPINE");
        assert_eq!(t["kind"], "satin");
        let t = ok(s.run_tool(
            "edit_text",
            &json!({ "object": t["index"], "text": "ALPINE CLUB", "kind": "fill" }),
        ));
        assert_eq!(t["lettering"]["text"], "ALPINE CLUB");
        assert_eq!(t["kind"], "fill");
        let dir = std::env::temp_dir().join(format!("zigzag-layout-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for fmt in ["jef", "vp3", "exp", "html"] {
            let p = dir.join(format!("d.{fmt}"));
            let r = s.run_tool(
                "export",
                &json!({ "format": fmt, "path": p.to_str().unwrap() }),
            );
            assert!(!r.is_error, "{fmt}: {}", text(&r));
        }
        let r = ok(s.run_tool(
            "open_file",
            &json!({ "path": dir.join("d.jef").to_str().unwrap() }),
        ));
        assert!(
            r["objects"]
                .as_array()
                .unwrap()
                .iter()
                .all(|o| o["kind"] == "manual")
        );
        let _ = std::fs::remove_dir_all(&dir);
        let bad = s.run_tool("add_text", &json!({ "text": "x", "font": "No Such Font" }));
        assert!(bad.is_error && text(&bad).contains("list_fonts"));
    }

    #[test]
    fn errors_are_helpful() {
        let mut s = Studio::with_file(None, None);
        let r = s.run_tool("set_object", &json!({ "object": 3 }));
        assert!(r.is_error && text(&r).contains("no object 3"));
        let r = s.run_tool("save", &json!({}));
        assert!(r.is_error && text(&r).contains("file name alone"));
        let r = s.run_tool(
            "add_svg",
            &json!({ "svg": "<svg xmlns='http://www.w3.org/2000/svg'/>" }),
        );
        assert!(r.is_error && text(&r).contains("nothing visible"));
        let r = s.run_tool("nope", &json!({}));
        assert!(r.is_error);
    }

    #[test]
    fn objects_can_be_hidden_and_locked() {
        use crate::commands::{Action, Flag};
        let mut s = Studio::with_file(None, None);
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="40mm" viewBox="0 0 60 40">
            <rect id="Ground" x="2" y="2" width="56" height="36" fill="#203040"/>
            <rect id="Patch" x="10" y="10" width="15" height="15" fill="#c00000"/>
            <rect id="Badge" x="35" y="10" width="15" height="15" fill="#c2c5c3"/>
        </svg>"##;
        let ok = |r: ToolResult| {
            assert!(!r.is_error, "{}", text(&r));
            serde_json::from_str::<Value>(&text(&r)).unwrap_or(Value::Null)
        };
        ok(s.run_tool("add_svg", &json!({ "svg": svg })));
        s.replan();
        let all = s.ed.design.stitch_count();
        let badge = s.ed.design.per_shape[2];
        assert!(badge > 100);

        // Hidden: not sewn (what's under it is filled again, with nothing
        // on top to leave room for), still there, and said so. Shown
        // again, it's as it was.
        let o = ok(s.run_tool("set_object", &json!({ "object": "Badge", "hidden": true })));
        assert_eq!(o["settings"]["hidden"], true);
        assert_eq!(o["stitches"], 0);
        s.replan();
        assert_eq!(s.ed.design.per_shape[2], 0);
        assert!(s.ed.design.per_shape[0] > 0 && s.ed.design.stitch_count() != all);
        assert_ne!(
            s.ed.doc.shapes[2].params.kind,
            Some(Kind::Skip),
            "its stitch type is kept"
        );
        let ids = |s: &Studio| -> Vec<String> {
            let svg = s.ed.doc.to_svg().unwrap();
            svg.split("id=\"")
                .skip(1)
                .filter_map(|t| t.split('"').next().map(str::to_string))
                .collect()
        };
        assert!(
            ids(&s)
                .iter()
                .any(|id| id.starts_with("Badge") && id.ends_with("hide=1")),
            "{:?}",
            ids(&s)
        );
        // (Kept in the file: opened again, it's still hidden.)
        let again =
            zigzag::document::Document::from_svg(&s.ed.doc.to_svg().unwrap(), "t", None).unwrap();
        assert!(again.shapes[2].params.hidden() && !again.shapes[1].params.hidden());
        assert_eq!(svg_names(&again), ["Ground", "Patch", "Badge"]);
        let o = ok(s.run_tool("set_object", &json!({ "object": "Badge", "hidden": false })));
        assert!(o["settings"].get("hidden").is_none());
        s.replan();
        assert_eq!(
            (s.ed.design.per_shape[2], s.ed.design.stitch_count()),
            (badge, all)
        );

        // Locked: the pointer goes through it to nothing (or to what's
        // under it), a selection box leaves it out, and so does Select
        // All. It still sews.
        let on_patch = P::new(-120.0, -20.0);
        let on_ground = P::new(-270.0, 150.0);
        assert_eq!(s.pick(on_patch, 5.0), Some(1));
        assert_eq!(s.pick(on_ground, 5.0), Some(0));
        ok(s.run_tool("set_object", &json!({ "object": "Ground", "locked": true })));
        assert!(
            ids(&s)
                .iter()
                .any(|id| id.starts_with("Ground") && id.ends_with("lock=1")),
            "{:?}",
            ids(&s)
        );
        assert_eq!(s.pick(on_ground, 5.0), None);
        assert_eq!(s.pick(on_patch, 5.0), Some(1));
        // A box over the patch and well inside the ground: the patch.
        // Unlocked, the ground's fill is touched too.
        assert_eq!(s.in_box(P::new(-190.0, -90.0), P::new(-60.0, 40.0)), [1]);
        // A box over both small ones.
        assert_eq!(s.in_box(P::new(-190.0, -90.0), P::new(190.0, 40.0)), [1, 2]);
        // One that only catches a corner of the badge.
        assert_eq!(s.in_box(P::new(190.0, 40.0), P::new(260.0, 120.0)), [2]);
        // And one over bare ground: nothing.
        assert_eq!(
            s.in_box(P::new(-280.0, 120.0), P::new(-200.0, 170.0)),
            Vec::<usize>::new()
        );
        s.run_action(Action::SelectAll);
        assert_eq!(s.sel_indices(), [1, 2]);
        s.replan();
        assert!(s.ed.design.per_shape[0] > 0);
        // Lock (⌘2) locks what's selected and lets go of it; Unlock All
        // brings everything back.
        assert!(s.action_enabled(Action::Lock) && s.action_enabled(Action::UnlockAll));
        s.run_action(Action::Lock);
        assert!(s.sel_indices().is_empty());
        assert!(s.flagged(&[0, 1, 2], Flag::Lock));
        assert!(!s.action_enabled(Action::Lock), "nothing selected");
        s.run_action(Action::UnlockAll);
        assert!(!s.ed.doc.shapes.iter().any(|x| x.params.locked()));
        assert!(!s.action_enabled(Action::UnlockAll));
        assert_eq!(s.in_box(P::new(-190.0, -90.0), P::new(-60.0, 40.0)), [0, 1]);
        // Hide (⌘3) and Show All, the same.
        s.set_selection(&[1]);
        s.run_action(Action::Hide);
        assert!(s.ed.doc.shapes[1].params.hidden() && s.sel_indices().is_empty());
        assert_eq!(s.pick(on_patch, 5.0), Some(0), "through the hidden patch");
        s.run_action(Action::ShowAll);
        assert!(!s.ed.doc.shapes.iter().any(|x| x.params.hidden()));
    }

    fn svg_names(d: &zigzag::document::Document) -> Vec<String> {
        zigzag::svg::display_names(&d.shapes)
    }

    #[test]
    fn an_object_answers_to_the_id_an_agent_gave_it() {
        // An agent that drew the design knows its objects by the ids it
        // wrote; ZigZag shows those with spaces, and without the settings.
        let mut s = Studio::with_file(None, None);
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="40mm" viewBox="0 0 60 40">
            <rect id="Face_mask_fill_a=-45" x="5" y="5" width="30" height="30" fill="#777e84"/>
            <rect id="Face_mask_shadow" x="8" y="8" width="20" height="20" fill="#25272b"/>
            <rect id="Left_eye_satin" x="40" y="5" width="12" height="3" fill="#c2c5c3"/>
        </svg>"##;
        let r = s.run_tool("add_svg", &json!({ "svg": svg }));
        assert!(!r.is_error, "{}", text(&r));
        assert_eq!(s.ed.names, ["Face mask", "Face mask shadow", "Left eye"]);
        for (given, object) in [
            ("Face_mask", 0),
            ("face_mask", 0),
            ("Face mask", 0),
            ("Face_mask_fill", 0),
            ("Face_mask_fill_a=-45", 0),
            ("Face_mask_shadow", 1),
            ("Left_eye", 2),
            ("Left_eye_satin", 2),
            // (Part of a name still finds it, when only one has it.)
            ("shadow", 1),
        ] {
            assert_eq!(s.resolve(Some(&json!(given))), Ok(object), "{given}");
        }
        let r = s.run_tool(
            "set_object",
            &json!({ "object": "Face_mask", "kind": "fill", "angle": 30, "terse": true }),
        );
        assert!(!r.is_error, "{}", text(&r));
        assert_eq!(s.ed.doc.shapes[0].params.angle, Some(30.0));
        // What isn't there still isn't, and says what is.
        let r = s.run_tool(
            "set_object",
            &json!({ "object": "Right_eye", "kind": "fill" }),
        );
        assert!(r.is_error && text(&r).contains("Objects: Face mask, Face mask shadow, Left eye"));
    }

    #[test]
    fn simplify_design_reports_what_it_comes_to() {
        let mut s = Studio::with_file(None, None);
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="80mm" height="40mm" viewBox="0 0 80 40">
            <rect id="Red" x="2" y="2" width="20" height="20" fill="#c80000"/>
            <rect id="Blue" x="26" y="2" width="20" height="20" fill="#0000c8"/>
            <rect id="Light_red" x="50" y="2" width="8" height="8" fill="#d7140a"/>
            <rect id="Speck" x="70" y="2" width="0.6" height="0.6" fill="#00a000"/>
        </svg>"##;
        let ok = |r: ToolResult| -> Value {
            assert!(!r.is_error, "{}", text(&r));
            serde_json::from_str(&text(&r)).unwrap()
        };
        let no = |r: ToolResult, why: &str| {
            assert!(r.is_error && text(&r).contains(why), "{}", text(&r));
        };
        ok(s.run_tool("add_svg", &json!({ "svg": svg })));
        let undo = s.ed.undo.len();
        // A dry run says what it would come to, and changes nothing.
        let args = json!({ "threads": 2, "min_size_mm": 1, "dry_run": true });
        let v = ok(s.run_tool("simplify_design", &args));
        assert_eq!(v["before"]["threads"], 4);
        assert_eq!(v["after"]["threads"], 2);
        assert_eq!(v["removed_objects"], 1);
        assert_eq!(v["changed"], false);
        assert_eq!((s.ed.doc.shapes.len(), s.ed.undo.len()), (4, undo));
        // For real: the speck goes, the light red sews in the red, each
        // thread once; one step to undo.
        let v = ok(s.run_tool(
            "simplify_design",
            &json!({ "threads": 2, "min_size_mm": 1 }),
        ));
        assert_eq!(v["changed"], true);
        assert_eq!(v["after"]["threads"], 2);
        assert_eq!(v["after"]["thread_changes"], 1);
        assert_eq!(
            v["merged_threads"],
            json!([{ "from": "#d7140a", "into": "#c80000" }])
        );
        assert_eq!(s.ed.doc.shapes.len(), 3);
        assert_eq!(s.ed.undo.len(), undo + 1);
        assert!(v["after"]["stitches"].as_u64() < v["before"]["stitches"].as_u64());
        // Uniting: the light red square doesn't touch the red, so nothing
        // to unite; with one over the red's edge there is.
        let v = ok(s.run_tool("simplify_design", &json!({ "unite": "all" })));
        assert_eq!(
            (v["united_objects"].as_u64(), v["changed"].as_bool()),
            (Some(0), Some(false))
        );
        let more = r##"<svg xmlns="http://www.w3.org/2000/svg" width="20mm" height="20mm" viewBox="0 0 20 20">
            <rect id="Patch" width="20" height="20" fill="#c80000"/>
        </svg>"##;
        ok(s.run_tool("add_svg", &json!({ "svg": more, "x_mm": -30, "y_mm": 5 })));
        let n = s.ed.doc.shapes.len();
        let v = ok(s.run_tool("simplify_design", &json!({ "unite": "all" })));
        assert!(v["united_objects"].as_u64() >= Some(1), "{v}");
        assert!(s.ed.doc.shapes.len() < n);
        assert!(!s.run_tool("undo", &json!({})).is_error);
        assert!(!s.run_tool("undo", &json!({})).is_error);
        assert_eq!(s.ed.doc.shapes.len(), 3);
        // Nothing more to do: nothing to undo either.
        let v = ok(s.run_tool("simplify_design", &json!({ "threads": 2 })));
        assert_eq!(v["changed"], false);
        assert_eq!(s.ed.undo.len(), undo + 1);
        // What it's asked has to make sense.
        no(
            s.run_tool("simplify_design", &json!({ "threads": 0 })),
            "threads",
        );
        no(
            s.run_tool("simplify_design", &json!({ "min_size_mm": 50 })),
            "min_size_mm",
        );
        no(
            s.run_tool("simplify_design", &json!({ "connect_mm": -1 })),
            "connect_mm",
        );
        no(
            s.run_tool("simplify_design", &json!({ "group_colors": "yes" })),
            "group_colors",
        );
        no(
            s.run_tool("simplify_design", &json!({ "unite": true })),
            "unite",
        );
        // Undone: the design as it was.
        assert!(!s.run_tool("undo", &json!({})).is_error);
        assert_eq!(s.ed.doc.shapes.len(), 4);
    }

    #[test]
    fn tools_do_what_they_say_at_the_edges() {
        // What a sweep of every tool against its description turned up.
        let mut s = Studio::with_file(None, None);
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="40mm" viewBox="0 0 60 40">
            <rect id="Big_patch" x="5" y="5" width="30" height="20" fill="#203040"/>
            <rect id="Small_patch" x="40" y="5" width="12" height="12" fill="#c00000"/>
        </svg>"##;
        let ok = |r: ToolResult| {
            assert!(!r.is_error, "{}", text(&r));
            text(&r)
        };
        let no = |r: ToolResult, why: &str| {
            assert!(r.is_error && text(&r).contains(why), "{}", text(&r));
        };
        ok(s.run_tool("add_svg", &json!({ "svg": svg })));

        // Lettering that's been scaled can still be edited (each edit after
        // one that set h_scale failed, with two transforms on the element).
        ok(s.run_tool("add_text", &json!({ "text": "CAMP", "y_mm": 30 })));
        let text_obj = s.ed.names.len() - 1;
        ok(s.run_tool("edit_text", &json!({ "object": text_obj, "h_scale": 150 })));
        let wide = shape_bounds(&s.ed.doc.shapes[text_obj]).width();
        ok(s.run_tool(
            "edit_text",
            &json!({ "object": text_obj, "color": "#00aa00" }),
        ));
        ok(s.run_tool(
            "transform_objects",
            &json!({ "objects": text_obj, "move_by_mm": [3, 0] }),
        ));
        ok(s.run_tool("edit_text", &json!({ "object": text_obj, "case": "upper" })));
        let still = shape_bounds(&s.ed.doc.shapes[text_obj]).width();
        assert!((wide - still).abs() < 1.0, "{wide} {still}");
        // A setting of the wrong sort is said, not passed over.
        no(
            s.run_tool(
                "edit_text",
                &json!({ "object": text_obj, "size_mm": "big" }),
            ),
            "`size_mm` must be a number",
        );
        no(
            s.run_tool("edit_text", &json!({ "object": text_obj, "bold": "yes" })),
            "`bold` must be true or false",
        );
        // Fonts to set type in: not the system's own, whose names begin
        // with a dot.
        let fonts = ok(s.run_tool("list_fonts", &json!({})));
        let fonts: Value = serde_json::from_str(&fonts).unwrap();
        assert!(
            fonts["fonts"]
                .as_array()
                .unwrap()
                .iter()
                .all(|f| !f.as_str().unwrap().starts_with('.'))
        );

        // A size of nothing isn't a size.
        no(
            s.run_tool("transform_objects", &json!({ "objects": 0, "width_mm": 0 })),
            "width_mm must be positive",
        );
        no(
            s.run_tool("render_preview", &json!({ "fit": "page" })),
            "fit must be design or hoop",
        );
        // One object, or a list, as for transform_objects.
        ok(s.run_tool("round_corners", &json!({ "objects": "Big_patch" })));
        ok(s.run_tool("simplify", &json!({ "objects": 1 })));
        // What set_document sets, get_design says.
        ok(s.run_tool(
            "set_document",
            &json!({ "connect_mm": 3, "over_sewn": true }),
        ));
        let d: Value = serde_json::from_str(&ok(s.run_tool("get_design", &json!({})))).unwrap();
        assert_eq!(d["document"]["connect_mm"], 3.0);
        assert_eq!(d["document"]["over_sewn"], true);
        // (And it's kept in the file, when it isn't the usual: cut.)
        assert!(s.ed.doc.to_svg().unwrap().contains(" oversewn=1"));
        ok(s.run_tool("set_document", &json!({ "over_sewn": false })));
        assert!(!s.ed.doc.to_svg().unwrap().contains("oversewn"));
        no(
            s.run_tool("set_document", &json!({ "over_sewn": "yes" })),
            "`over_sewn` must be true or false",
        );

        // Files: save writes SVG and nothing else; export without a format
        // goes by what the path ends in; a file that can't be opened says
        // what can.
        let dir = std::env::temp_dir().join(format!("zigzag-edges-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let at = |n: &str| dir.join(n).display().to_string();
        no(
            s.run_tool("save", &json!({ "path": at("x.txt") })),
            "must end in .svg",
        );
        assert!(!dir.join("x.txt").exists());
        ok(s.run_tool("export", &json!({ "path": at("x.dst") })));
        assert_eq!(&std::fs::read(dir.join("x.dst")).unwrap()[..3], b"LA:");
        no(
            s.run_tool("export", &json!({ "path": at("x.bin") })),
            "format is required",
        );
        // A format that's written but not read says so; VP3 is read.
        ok(s.run_tool("export", &json!({ "path": at("x.pen"), "format": "pen" })));
        no(
            s.run_tool("open_file", &json!({ "path": at("x.pen") })),
            "isn't a file ZigZag can open",
        );
        ok(s.run_tool("export", &json!({ "path": at("x.vp3"), "format": "vp3" })));
        ok(s.run_tool("open_file", &json!({ "path": at("x.vp3") })));
        // A file name alone goes in the exports folder (made if it isn't
        // there), and the answer says where; a folder under it too; out of
        // it with .. is refused.
        let out = dir.join("exports");
        s.prefs.exports_folder = Some(out.clone());
        let said = text(&s.run_tool("export", &json!({ "path": "Rose.dst" })));
        assert!(said.contains(&out.join("Rose.dst").display().to_string()), "{said}");
        assert_eq!(&std::fs::read(out.join("Rose.dst")).unwrap()[..3], b"LA:");
        ok(s.run_tool("export", &json!({ "path": "orders/Rose.pes" })));
        assert!(out.join("orders").join("Rose.pes").is_file());
        ok(s.run_tool("save", &json!({ "path": "Rose.svg" })));
        assert!(out.join("Rose.svg").is_file());
        no(s.run_tool("export", &json!({ "path": "../Rose.dst" })), "without ..");
        assert!(!dir.join("Rose.dst").exists());
        let _ = std::fs::remove_dir_all(&dir);

        // A batch step that isn't {tool, arguments} says what a step is.
        no(
            s.run_tool(
                "batch",
                &json!({ "steps": [{ "tool": "set_object", "args": { "object": 0, "kind": "fill" } }] }),
            ),
            "a step doesn't take `args`",
        );
        no(
            s.run_tool("batch", &json!({ "steps": [{ "arguments": {} }] })),
            "a step needs a `tool`",
        );
    }

    fn http(port: u16, body: &str, origin: Option<&str>) -> (u16, String) {
        http_as(port, body, origin, "application/json")
    }

    fn http_as(port: u16, body: &str, origin: Option<&str>, kind: &str) -> (u16, String) {
        http_to(port, body, origin, kind, &format!("127.0.0.1:{port}"))
    }

    /// An HTTP reply's head and body. A long body, the tool list for one,
    /// comes in chunks, each after its length in hex on a line of its own;
    /// they're joined as bytes, as a chunk can end inside a character.
    fn read_reply(sock: &mut std::net::TcpStream) -> (String, String) {
        let mut raw = Vec::new();
        sock.read_to_end(&mut raw).unwrap();
        let end = raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        let head = String::from_utf8(raw[..end].to_vec()).unwrap();
        let mut rest = &raw[end + 4..];
        if !head.to_ascii_lowercase().contains("transfer-encoding: chunked") {
            return (head, String::from_utf8(rest.to_vec()).unwrap());
        }
        let mut body = Vec::new();
        loop {
            let eol = rest.windows(2).position(|w| w == b"\r\n").unwrap();
            let n = usize::from_str_radix(std::str::from_utf8(&rest[..eol]).unwrap().trim(), 16).unwrap();
            if n == 0 {
                break;
            }
            body.extend_from_slice(&rest[eol + 2..eol + 2 + n]);
            rest = &rest[eol + 2 + n..];
            rest = rest.strip_prefix(b"\r\n").unwrap_or(rest);
        }
        (head, String::from_utf8(body).unwrap())
    }

    fn http_to(port: u16, body: &str, origin: Option<&str>, kind: &str, host: &str) -> (u16, String) {
        let mut sock = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        let origin = origin
            .map(|o| format!("Origin: {o}\r\n"))
            .unwrap_or_default();
        write!(sock, "POST /mcp HTTP/1.1\r\nHost: {host}\r\nContent-Type: {kind}\r\n{origin}Content-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        let (head, body) = read_reply(&mut sock);
        (
            head.split_whitespace().nth(1).unwrap().parse().unwrap(),
            body,
        )
    }

    /// A real JSON-RPC session over HTTP, with tool calls answered by the
    /// "UI thread" (this test's main thread) through `handle_mcp`.
    #[test]
    fn json_rpc_over_http() {
        let server = crate::mcp::start(0, tool_specs(), INSTRUCTIONS.into(), || {}).unwrap();
        let port = server.addr.port();
        let mut studio = Studio::with_file(None, None);
        studio.mcp = Some(server);

        let client = std::thread::spawn(move || {
            let (code, body) = http(
                port,
                r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"t","version":"1"}}}"#,
                None,
            );
            assert_eq!(code, 200);
            let v: Value = serde_json::from_str(&body).unwrap();
            assert_eq!(v["result"]["serverInfo"]["name"], "zigzag");
            assert!(
                v["result"]["instructions"]
                    .as_str()
                    .unwrap()
                    .contains("millimetres")
            );

            let (code, body) = http(
                port,
                r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
                None,
            );
            assert_eq!((code, body.as_str()), (202, ""));

            let (_, body) = http(
                port,
                r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
                None,
            );
            let v: Value = serde_json::from_str(&body).unwrap();
            assert!(v["result"]["tools"].as_array().unwrap().len() >= 12);

            let call = json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"add_svg","arguments":{"svg": BADGE, "width_mm": 40}}});
            let (_, body) = http(port, &call.to_string(), Some("http://localhost:5173"));
            let v: Value = serde_json::from_str(&body).unwrap();
            assert_eq!(v["result"]["isError"], false, "{body}");

            let call = json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"render_preview","arguments":{"width_px": 300}}});
            let (_, body) = http(port, &call.to_string(), None);
            let v: Value = serde_json::from_str(&body).unwrap();
            assert_eq!(v["result"]["content"][0]["type"], "image");
            assert_eq!(v["result"]["content"][0]["mimeType"], "image/png");

            // Other websites can't drive the studio.
            let (code, _) = http(
                port,
                r#"{"jsonrpc":"2.0","id":5,"method":"tools/list"}"#,
                Some("https://evil.example"),
            );
            assert_eq!(code, 403);
            // Nor a page whose own domain is pointed at this machine (it
            // asks by that name); this machine's names are let through.
            let list = r#"{"jsonrpc":"2.0","id":6,"method":"tools/list"}"#;
            for (host, want) in [
                ("evil.example:7878", 403),
                ("127.0.0.1.evil.example", 403),
                ("localhost", 200),
                ("[::1]:7878", 200),
            ] {
                let (code, _) = http_to(port, list, None, "application/json", host);
                assert_eq!(code, want, "{host}");
            }
            // Nor from a sandboxed iframe (Origin: null), which any site can make.
            let export = r#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"export","arguments":{"format":"dst","path":"/tmp/zigzag-pwned.dst"}}}"#;
            let (code, _) = http(port, export, Some("null"));
            assert_eq!(code, 403);
            // Nor as a "simple" text post, which browsers send without a
            // CORS preflight (and charset parameters still count as JSON).
            let (code, _) = http_as(port, export, None, "text/plain");
            assert_eq!(code, 415);
            let (code, _) = http_as(
                port,
                r#"{"jsonrpc":"2.0","id":8,"method":"tools/list"}"#,
                None,
                "application/json; charset=utf-8",
            );
            assert_eq!(code, 200);
            assert!(
                !std::path::Path::new("/tmp/zigzag-pwned.dst").exists(),
                "nothing was written"
            );

            let (_, body) = http(port, r#"{"jsonrpc":"2.0","id":6,"method":"bogus"}"#, None);
            assert!(body.contains("-32601"));
        });
        while !client.is_finished() {
            studio.handle_mcp(None);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        client.join().unwrap();
        assert_eq!(
            studio.ed.doc.shapes.len(),
            4,
            "the agent's artwork is on the canvas"
        );
    }

    /// A big design's edit, asked for a short answer, is planned on the
    /// worker: the UI thread goes on between frames, and the answer (with
    /// what the edit broke) goes once the plan is back.
    #[test]
    fn a_slow_designs_edit_is_answered_once_the_worker_has_planned_it() {
        let server = crate::mcp::start(0, tool_specs(), INSTRUCTIONS.into(), || {}).unwrap();
        let port = server.addr.port();
        let path =
            std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/examples/badge.svg"));
        let mut studio = Studio::with_file(Some(path), None);
        studio.replan();
        studio.mcp = Some(server);
        // As if its last plan had been slow.
        studio.ed.planner.slow = true;
        let sun = studio.ed.names.iter().position(|n| n == "sun").unwrap();
        let before = studio.ed.design.per_shape[sun];
        let ctx = eframe::egui::Context::default();
        let client = std::thread::spawn(move || {
            let call = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"set_object","arguments":{"object":"sun","spacing_mm":0.8,"terse":true}}});
            let (_, body) = http(port, &call.to_string(), None);
            // And the next call, which waits for it.
            let call = json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"get_design","arguments":{}}});
            let (_, next) = http(port, &call.to_string(), None);
            (body, next)
        });
        let mut waited = false;
        while !client.is_finished() {
            studio.handle_mcp(Some(&ctx));
            waited |= studio.mcp_waiting.is_some();
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let (body, next) = client.join().unwrap();
        assert!(waited, "the answer waited for the worker's plan");
        let v: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v["result"]["isError"], false, "{body}");
        let answer: Value =
            serde_json::from_str(v["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(answer["ok"], true);
        assert!(answer["new_problems"].is_array(), "{answer}");
        let v: Value = serde_json::from_str(&next).unwrap();
        assert_eq!(v["result"]["isError"], false, "{next}");
        // The plan it answered after is the edit's.
        assert!(!studio.ed.planner.pending && studio.mcp_waiting.is_none());
        assert_ne!(studio.ed.design.per_shape[sun], before);
    }

    /// An agent that starts the design over (`replace`) leaves the picture
    /// that's being drawn over where it is.
    #[test]
    fn replacing_the_design_keeps_the_picture_its_drawn_over() {
        let mut s = Studio::with_file(None, None);
        ok(s.run_tool("add_svg", &json!({ "svg": BADGE, "width_mm": 20.0 })));
        let source: std::sync::Arc<str> = "data:image/png;base64,NOT_IMAGE_BYTES".into();
        s.structural(|d| d.add_reference(source.clone(), 300.0, 200.0).map(|_| ())).unwrap();
        let was = s.ed.doc.images().unwrap();
        assert_eq!(was.len(), 1);
        ok(s.run_tool("add_svg", &json!({ "svg": BADGE, "width_mm": 30.0, "replace": true })));
        let now = s.ed.doc.images().unwrap();
        assert_eq!(now.len(), 1);
        assert_eq!(&*now[0].source.source, &*source);
        for (a, b) in was[0].corners.iter().zip(now[0].corners) {
            assert!(a.dist(b) < 0.5, "{a:?} then {b:?}");
        }
        // (And with none, it's the empty document it was.)
        let mut plain = Studio::with_file(None, None);
        ok(plain.run_tool("add_svg", &json!({ "svg": BADGE, "replace": true })));
        assert!(plain.ed.doc.references.is_empty());
    }

    /// A call of the panel's agent that's still waiting when its turn is
    /// over (it was stopped, or ran out of time, during a drag or a plan)
    /// isn't run on the document in front after all. An agent connected
    /// from outside is answered as ever.
    #[test]
    fn a_stopped_agents_waiting_call_isnt_run() {
        let server = crate::mcp::start(0, tool_specs(), INSTRUCTIONS.into(), || {}).unwrap();
        let port = server.addr.port();
        let path =
            std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/examples/badge.svg"));
        let mut studio = Studio::with_file(Some(path), None);
        studio.replan();
        studio.mcp = Some(server);
        let n = studio.ed.doc.shapes.len();
        assert_eq!(studio.agent_tab(), None, "no agent of the panel's is at work");
        let client = std::thread::spawn(move || {
            let call = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"delete_object","arguments":{"object":"sun"}}}).to_string();
            let post = |to: &str| {
                let mut sock = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
                write!(sock, "POST {to} HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{call}", call.len()).unwrap();
                let mut out = String::new();
                sock.read_to_string(&mut out).unwrap();
                out
            };
            (post("/mcp?panel=1"), post("/mcp"))
        });
        while !client.is_finished() {
            studio.handle_mcp(None);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let (panel, outside) = client.join().unwrap();
        assert!(panel.contains("That turn has ended."), "{panel}");
        assert!(!outside.contains("That turn has ended."), "{outside}");
        assert_eq!(studio.ed.doc.shapes.len(), n - 1, "only the outside agent's was run");
    }

    /// A tool kept from a caller can't be reached inside a batch: each
    /// step is asked about as a call of its own would be.
    #[test]
    fn a_batch_step_is_refused_what_its_caller_may_not_use() {
        use crate::agent::Role;
        let mut s = Studio::with_file(None, None);
        ok(s.run_tool("add_svg", &json!({ "svg": BADGE, "width_mm": 20.0 })));
        let n = s.ed.doc.shapes.len();
        let undo = s.ed.undo.len();
        // The work agent has no make_picture, in a batch or out of one.
        s.agent.caller = Caller::Panel(Role::Work);
        let r = s.run_tool(
            "batch",
            &json!({ "steps": [
                { "tool": "delete_object", "arguments": { "object": 0 } },
                { "tool": "make_picture", "arguments": { "prompt": "a cat" } },
            ] }),
        );
        assert!(r.is_error, "{r:?}");
        assert!(text(&r).contains("make_picture") && text(&r).contains("Nothing was changed"), "{}", text(&r));
        assert_eq!((s.ed.doc.shapes.len(), s.ed.undo.len()), (n, undo));
        // An agent on this computer: every tool, as before.
        s.agent.caller = Caller::Local;
        ok(s.run_tool("batch", &json!({ "steps": [{ "tool": "delete_object", "arguments": { "object": 0 } }] })));
        assert!(s.ed.doc.shapes.len() < n);
    }

    /// An agent elsewhere gets what the person allowed it: looking with
    /// Read, changing too with Edit, and never files on this computer
    /// or the machine, in a batch or out of one.
    #[test]
    fn an_agent_elsewhere_gets_only_what_it_was_allowed() {
        let mut s = Studio::with_file(None, None);
        ok(s.run_tool("add_svg", &json!({ "svg": BADGE, "width_mm": 20.0 })));
        let n = s.ed.doc.shapes.len();
        // Read: it looks, and changes nothing, batched or not.
        ok(s.answer_remote_call(Scope::Read, "get_design", &json!({})));
        let r = s.answer_remote_call(Scope::Read, "delete_object", &json!({ "object": 0 }));
        assert!(r.is_error && text(&r).contains("only to look"), "{}", text(&r));
        let r = s.answer_remote_call(
            Scope::Read,
            "batch",
            &json!({ "steps": [{ "tool": "delete_object", "arguments": { "object": 0 } }] }),
        );
        assert!(r.is_error, "{r:?}");
        assert_eq!(s.ed.doc.shapes.len(), n);
        // Nor is the call's caller left behind for the next one.
        assert_eq!(s.agent.caller, Caller::Local);
        // Edit: it changes the design, but still reaches no file.
        let out = std::env::temp_dir().join("zigzag-remote-refused.pes");
        let _ = std::fs::remove_file(&out);
        let r = s.answer_remote_call(
            Scope::Edit,
            "batch",
            &json!({ "atomic": false, "steps": [
                { "tool": "delete_object", "arguments": { "object": 0 } },
                { "tool": "export", "arguments": { "format": "pes", "path": out.to_str().unwrap() } },
            ] }),
        );
        assert!(r.is_error && text(&r).contains("isn't given to agents working from elsewhere"), "{}", text(&r));
        assert!(s.ed.doc.shapes.len() < n, "the step before it was kept");
        assert!(!out.exists());
        // The lists: every tool named in the allowlist is one there is,
        // and none that reaches this computer or waits for the person.
        let all = tool_specs();
        let names = |v: &Value| -> Vec<String> {
            v.as_array().unwrap().iter().filter_map(|t| t["name"].as_str().map(str::to_string)).collect()
        };
        let read = names(&remote_specs(&all, Scope::Read));
        let edit = names(&remote_specs(&all, Scope::Edit));
        assert_eq!((read.len(), edit.len()), (16, 57), "{read:?} {edit:?}");
        assert!(read.iter().all(|n| edit.contains(n)));
        for n in [
            "open_file", "save", "export", "export_names", "export_sizes", "place_file", "trace_image",
            "reference_shapes", "send_to_machine", "send_to_skitch", "machine_status",
            "offer_choices", "ask_teach_or_do", "teach", "make_picture",
        ] {
            assert!(names(&all).iter().any(|t| t == n), "{n} is a tool");
            assert!(!edit.iter().any(|t| t == n), "{n}");
            assert!(remote_refuses(Scope::Edit, n).is_some(), "{n}");
        }
        // What's on screen is the person's window, not the design: no
        // agent elsewhere is read it, whatever it was allowed.
        for scope in [Scope::Read, Scope::Edit] {
            let r = s.answer_remote_call(scope, "gui_guide", &json!({ "topic": "screen" }));
            assert!(r.is_error && text(&r).contains("screen topic isn't given"), "{}", text(&r));
            assert!(remote_refuses_call(scope, "gui_guide", &json!({ "topic": "tools" })).is_none());
        }
    }

    /// The Agent panel's two agents are given a tool list each, and
    /// instructions each, by the role in the address they reach the
    /// studio by; any other agent is given everything.
    #[test]
    fn the_teacher_and_the_work_agent_are_given_their_own_tools() {
        use crate::agent::Role;
        use std::io::Write;
        let all = tool_specs();
        let names = |v: &Value| -> Vec<String> {
            v.as_array().unwrap().iter().filter_map(|t| t["name"].as_str().map(str::to_string)).collect()
        };
        let every = names(&all);
        // The teacher: what reads, the guide and teach. Nothing that edits.
        let teacher = names(&specs_for(&all, Some(Role::Teacher)));
        assert!(teacher.iter().all(|n| teacher_tool(n)) && teacher.len() == 17, "{teacher:?}");
        for n in ["teach", "gui_guide", "get_design", "render_preview"] {
            assert!(teacher.iter().any(|t| t == n), "{n}");
        }
        for n in ["set_object", "add_svg", "delete_object", "edit_path", "save", "export", "undo", "select", "batch", "open_file", "ask_teach_or_do"] {
            assert!(!teacher.iter().any(|t| t == n), "{n}");
            assert!(role_refuses(Role::Teacher, n).is_some(), "{n}");
        }
        // The work agent: everything but teach and make_picture, and a card that doesn't
        // send it to a tool it hasn't got.
        let work = specs_for(&all, Some(Role::Work));
        let listed = names(&work);
        assert_eq!(listed.len(), every.len() - 2);
        assert!(!listed.iter().any(|n| n == "teach") && role_refuses(Role::Work, "teach").is_some());
        assert!(role_refuses(Role::Work, "set_object").is_none());
        let card = work.as_array().unwrap().iter().find(|t| t["name"] == "ask_teach_or_do").unwrap()["description"].as_str().unwrap();
        assert!(!card.contains("go straight to teach") && !card.contains("show it with teach"), "{card}");
        assert!(card.contains("the teacher, another agent"), "{card}");
        // Any other agent: all of it, as it was.
        assert_eq!(specs_for(&all, None), all);
        // Their instructions: the work agent's say nothing of how lessons
        // are given, and the teacher's nothing of how designs are made.
        assert!(INSTRUCTIONS.contains(TEACH_SENTENCE));
        let w = instructions_for(INSTRUCTIONS, Some(Role::Work));
        assert!(!w.contains("teaching mode") && !w.contains("teach carries") && w.contains("another agent's work"), "{w}");
        let t = instructions_for(INSTRUCTIONS, Some(Role::Teacher));
        assert!(t.contains("You are its teacher") && !t.contains("add_svg") && !t.contains("set_object"), "{t}");
        assert_eq!(instructions_for(INSTRUCTIONS, None), INSTRUCTIONS);
        // Over the wire: by the role in the address, for the panel's own
        // agents only.
        let server = crate::mcp::start(0, tool_specs(), INSTRUCTIONS.into(), || {}).unwrap();
        let port = server.addr.port();
        let ask = |to: &str, method: &str| -> Value {
            let body = json!({"jsonrpc":"2.0","id":1,"method":method,"params":{}}).to_string();
            let mut sock = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
            write!(sock, "POST {to} HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
            serde_json::from_str(&read_reply(&mut sock).1).unwrap()
        };
        let listed = |to: &str| names(&ask(to, "tools/list")["result"]["tools"]);
        assert_eq!(listed("/mcp?panel=1&role=teacher"), teacher);
        assert_eq!(listed("/mcp?panel=1&role=work").len(), every.len() - 2);
        assert_eq!(listed("/mcp?panel=1"), every);
        assert_eq!(listed("/mcp"), every);
        assert_eq!(listed("/mcp?role=teacher"), every, "a role is the panel's agents' alone");
        let told = |to: &str| ask(to, "initialize")["result"]["instructions"].as_str().unwrap().to_string();
        assert!(told("/mcp?panel=1&role=teacher").contains("You are its teacher"));
        assert!(!told("/mcp?panel=1&role=work").contains("teaching mode"));
        assert_eq!(told("/mcp"), INSTRUCTIONS);
    }

    /// "$N.name" names what step N added, when it added one object (as an
    /// agent writes it for combine_shapes, say); with more, the error says
    /// what the result has and how to name one.
    #[test]
    fn a_batch_step_names_the_one_object_an_earlier_step_added() {
        let mut s = Studio::with_file(None, None);
        let one = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><path id="leaf" fill="#336633" d="M0 0 H10 V10 H0 Z"/></svg>"##;
        let r = s.run_tool(
            "batch",
            &json!({ "steps": [
                { "tool": "add_svg", "arguments": { "svg": one, "width_mm": 20.0 } },
                { "tool": "set_object", "arguments": { "object": "$0.name", "color": "#f47b20" } },
            ] }),
        );
        ok(r);
        let leaf = s.ed.names.iter().position(|n| n == "leaf").unwrap();
        assert_eq!(s.ed.doc.shapes[leaf].color, [0xf4, 0x7b, 0x20]);
        // More than one: which isn't guessed.
        let r = s.run_tool(
            "batch",
            &json!({ "steps": [
                { "tool": "add_svg", "arguments": { "svg": BADGE, "width_mm": 20.0 } },
                { "tool": "set_object", "arguments": { "object": "$0.name", "angle": 30 } },
            ] }),
        );
        assert!(r.is_error);
        let e = text(&r);
        assert!(e.contains("`added`") && e.contains("$0.added.0.name"), "{e}");
    }

    #[test]
    fn misspelt_arguments_are_refused_with_what_the_tool_takes() {
        let mut s = Studio::with_file(None, None);
        ok(s.run_tool("add_svg", &json!({ "svg": BADGE })));
        let r = s.run_tool("set_object", &json!({ "object": 0, "widht_mm": 2.0 }));
        assert!(r.is_error);
        let t = text(&r);
        assert!(t.contains("`widht_mm`") && t.contains("`width_mm`"), "{t}");
    }

    #[test]
    fn every_tool_refuses_an_argument_of_the_wrong_kind() {
        let mut s = Studio::with_file(None, None);
        ok(s.run_tool("add_svg", &json!({ "svg": BADGE })));
        let was = s.ed.doc.to_svg().unwrap();
        // Asked for a dry run in the wrong words, nothing is done for real.
        let folder = std::env::temp_dir().join(format!("zigzag-dry-{}", std::process::id()));
        for (tool, args) in [
            ("clean_up", json!({ "dry_run": "true", "tiny_mm": 90 })),
            ("simplify_design", json!({ "dry_run": "true", "threads": 1 })),
            ("export_names", json!({ "dry_run": "true", "names": ["Al"], "folder": folder })),
            ("export_sizes", json!({ "dry_run": "true", "path": folder.join("sizes.zip") })),
        ] {
            let r = s.run_tool(tool, &args);
            assert!(r.is_error && text(&r).contains("`dry_run` must be true or false"), "{tool}: {}", text(&r));
        }
        assert!(!folder.exists());
        // And every argument of every tool, given each kind it isn't.
        let (mut tried, specs) = (0, cached_tool_specs());
        for t in specs.as_array().unwrap() {
            let name = t["name"].as_str().unwrap();
            for (key, schema) in t["inputSchema"]["properties"].as_object().unwrap() {
                let says = schema.to_string();
                assert!(schema.get("type").or(schema.get("oneOf")).is_some(), "{name} doesn't say what `{key}` is");
                for (kind, wrong) in [
                    ("boolean", json!(true)),
                    ("number", json!(1.5)),
                    ("string", json!("true")),
                    ("array", json!([[true]])),
                    ("object", json!({ "x": 1 })),
                ] {
                    // (Not one of its kinds, nor of what a list of its holds.)
                    if says.contains(&format!("\"{kind}\"")) {
                        continue;
                    }
                    let r = s.run_tool(name, &json!({ key: wrong }));
                    assert!(r.is_error && text(&r).contains(&format!("`{key}")), "{name} {key} {kind}: {}", text(&r));
                    tried += 1;
                }
            }
        }
        assert!(tried > 500, "{tried}");
        assert_eq!(s.ed.doc.to_svg().unwrap(), was);
    }

    #[test]
    fn an_atomic_batch_is_one_undo_step_and_passes_results_on() {
        let mut s = Studio::with_file(None, None);
        let undo0 = s.ed.undo.len();
        let r = ok(s.run_tool(
            "batch",
            &json!({
                "label": "Badge in satin",
                "steps": [
                    { "tool": "add_svg", "arguments": { "svg": BADGE } },
                    { "tool": "set_object", "arguments": { "object": "$0.added.2.name", "kind": "satin" } },
                    { "tool": "get_design" }
                ]
            }),
        ));
        assert_eq!(r["results"].as_array().unwrap().len(), 3);
        assert_eq!(s.ed.undo.len(), undo0 + 1, "one undo step");
        let bar = r["results"][0]["result"]["added"][2]["name"]
            .as_str()
            .unwrap()
            .to_string();
        let i = s.ed.names.iter().position(|n| *n == bar).unwrap();
        assert_eq!(s.ed.doc.shapes[i].params.kind, Some(Kind::Satin));
        assert_eq!(s.ws.status, "Badge in satin");
    }

    /// Later steps of a batch name objects as they are after the earlier ones.
    #[test]
    fn a_batch_step_after_a_delete_finds_objects_by_name() {
        let mut s = Studio::with_file(None, None);
        ok(s.run_tool("add_svg", &json!({ "svg": BADGE })));
        let names = s.ed.names.clone();
        assert!(names.len() >= 3);
        let (first, last) = (names[0].clone(), names.last().unwrap().clone());
        let uid = s.ed.doc.shapes.last().unwrap().uid;
        ok(s.run_tool(
            "batch",
            &json!({ "steps": [
                { "tool": "delete_object", "arguments": { "object": first } },
                { "tool": "set_object", "arguments": { "object": last, "spacing_mm": 0.7 } }
            ] }),
        ));
        assert_eq!(s.ed.doc.shapes.len(), names.len() - 1);
        let edited = s.ed.doc.shapes.iter().find(|x| x.uid == uid).unwrap();
        assert_eq!(edited.params.spacing, Some(0.7));
        assert_eq!(s.ed.names.len(), s.ed.doc.shapes.len());
    }

    /// A batch that goes to another document leaves the first one's redo
    /// steps with it (they were put on the document it ended in).
    #[test]
    fn a_batch_that_changes_document_leaves_redo_where_it_was() {
        let mut s = Studio::with_file(None, None);
        ok(s.run_tool("add_svg", &json!({ "svg": BADGE })));
        s.run_tool("undo", &json!({}));
        assert_eq!(s.ed.redo.len(), 1);
        ok(s.run_tool(
            "batch",
            &json!({ "atomic": false, "steps": [ { "tool": "new_document", "arguments": {} } ] }),
        ));
        assert_eq!(s.tabs.active, 1, "in the new document");
        assert!(s.ed.redo.is_empty(), "nothing to redo in a new document");
        s.switch_tab(0);
        assert_eq!(s.ed.redo.len(), 1, "the first document's redo is still its own");
    }

    #[test]
    fn a_batch_thats_not_atomic_can_undo_and_redo() {
        let mut s = Studio::with_file(None, None);
        ok(s.run_tool("add_svg", &json!({ "svg": BADGE })));
        let n = s.ed.doc.shapes.len();
        let batch = |s: &mut Studio, steps: Value| {
            ok(s.run_tool("batch", &json!({ "atomic": false, "steps": steps })))
        };
        batch(&mut s, json!([{ "tool": "undo" }]));
        assert_eq!((s.ed.doc.shapes.len(), s.ed.redo.len()), (0, 1));
        // Reading changes nothing; the redo from before the batch is done.
        batch(&mut s, json!([{ "tool": "get_design" }, { "tool": "redo" }]));
        assert_eq!((s.ed.doc.shapes.len(), s.ed.redo.len()), (n, 0));
        // A change in it leaves nothing to redo.
        batch(&mut s, json!([{ "tool": "undo" }, { "tool": "add_svg", "arguments": { "svg": BADGE } }]));
        assert!(s.ed.redo.is_empty());
        // An all-or-nothing one that only reads keeps it, as before.
        s.run_tool("undo", &json!({}));
        ok(s.run_tool("batch", &json!({ "steps": [{ "tool": "get_design" }] })));
        assert_eq!(s.ed.redo.len(), 1);
    }

    #[test]
    fn a_failing_atomic_batch_changes_nothing() {
        let mut s = Studio::with_file(None, None);
        ok(s.run_tool("add_svg", &json!({ "svg": BADGE })));
        let (n, undo) = (s.ed.doc.shapes.len(), s.ed.undo.len());
        s.ed.modified = true;
        let failed = |r: ToolResult| -> Value {
            assert!(r.is_error, "a failed batch is an error for MCP clients");
            serde_json::from_str(&text(&r)).unwrap()
        };
        let r = failed(s.run_tool(
            "batch",
            &json!({ "steps": [
                { "tool": "add_svg", "arguments": { "svg": BADGE } },
                { "tool": "set_object", "arguments": { "object": "nope", "kind": "satin" } }
            ] }),
        ));
        assert!(
            r["error"].as_str().unwrap().contains("Step 1 (set_object)"),
            "{r}"
        );
        assert_eq!(s.ed.doc.shapes.len(), n, "the first step was rolled back");
        assert_eq!(s.ed.undo.len(), undo);
        assert!(s.ed.modified, "still unsaved");
        // Opening a file would clear the history: refused, nothing lost.
        let r = failed(s.run_tool(
            "batch",
            &json!({ "steps": [ { "tool": "open_file", "arguments": { "path": "/tmp/x.svg" } } ] }),
        ));
        assert!(r["error"].as_str().unwrap().contains("open_file"), "{r}");
        assert_eq!(s.ed.undo.len(), undo);
        // "$$" is a literal dollar sign, not a step reference.
        let r = ok(s.run_tool(
            "batch",
            &json!({ "steps": [ { "tool": "add_text", "arguments": { "text": "$$5" } } ] }),
        ));
        let name = r["results"][0]["result"]["name"]
            .as_str()
            .unwrap()
            .to_string();
        let i = s.ed.names.iter().position(|x| *x == name).unwrap();
        assert_eq!(s.ed.doc.lettering(i).unwrap().text, "$5");
        s.run_tool("undo", &json!({}));
        // Not atomic: the first step stays.
        failed(s.run_tool(
            "batch",
            &json!({ "atomic": false, "steps": [
                { "tool": "add_svg", "arguments": { "svg": BADGE } },
                { "tool": "set_object", "arguments": { "object": "nope" } }
            ] }),
        ));
        assert_eq!(s.ed.doc.shapes.len(), n * 2);
    }

    #[test]
    fn a_trace_keeps_to_the_designs_threads_and_says_what_it_costs() {
        let dir = std::env::temp_dir().join(format!("tl-palette-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let png = dir.join("mark.png");
        // A red a shade off the design's, and a blue the design hasn't got.
        let img = vectorcraft_trace::Raster::from_fn(120, 60, |x, y| {
            if (10..50).contains(&x) && (10..50).contains(&y) {
                [215, 30, 40, 255]
            } else if (70..110).contains(&x) && (10..50).contains(&y) {
                [20, 50, 190, 255]
            } else {
                [255, 255, 255, 255]
            }
        });
        std::fs::write(&png, img.encode_png()).unwrap();
        let mut s = Studio::with_file(None, None);
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 40"><rect id="Red" width="20" height="20" fill="#c8141e"/></svg>"##;
        ok(s.run_tool(
            "add_svg",
            &json!({ "svg": svg, "replace": true, "x_mm": -30 }),
        ));
        let r = ok(s.run_tool(
            "trace_image",
            &json!({ "path": png.to_str().unwrap(), "width_mm": 40.0, "x_mm": 20, "palette": "design" }),
        ));
        assert!(
            r["colors"].as_array().unwrap().contains(&json!("#c8141e")),
            "{r}"
        );
        assert_eq!(
            r["new_colors"].as_array().unwrap().len(),
            1,
            "only the blue: {r}"
        );
        assert!(r["trims"]["after"].as_u64().unwrap() >= r["trims"]["before"].as_u64().unwrap());
        // The short answer keeps what it costs.
        s.run_tool("undo", &json!({}));
        let r = ok(s.run_tool(
            "trace_image",
            &json!({ "path": png.to_str().unwrap(), "width_mm": 40.0, "palette": ["#c8141e", "#1432be"], "terse": true }),
        ));
        assert_eq!(r["new_colors"], json!([]), "{r}");
        assert!(r["trims"].is_object(), "{r}");
        assert!(
            s.run_tool(
                "trace_image",
                &json!({ "path": png.to_str().unwrap(), "palette": ["red"] })
            )
            .is_error
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn trace_image_and_round_corners() {
        let dir = std::env::temp_dir().join(format!("tl-tools-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let png = dir.join("mark.png");
        let img = vectorcraft_trace::Raster::from_fn(120, 60, |x, y| {
            if (10..50).contains(&x) && (10..50).contains(&y) {
                [200, 20, 30, 255]
            } else if (70..110).contains(&x) && (10..50).contains(&y) {
                [20, 50, 190, 255]
            } else {
                [255, 255, 255, 255]
            }
        });
        std::fs::write(&png, img.encode_png()).unwrap();
        let mut s = Studio::with_file(None, None);
        let r = ok(s.run_tool(
            "trace_image",
            &json!({ "path": png.to_str().unwrap(), "width_mm": 60.0, "threads": "brother" }),
        ));
        assert_eq!(r["added"].as_array().unwrap().len(), 2, "{r}");
        assert_eq!(r["traced_as"], "flat logo");
        let names: Vec<String> = r["added"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| o["name"].as_str().unwrap().into())
            .collect();
        let r = s.run_tool(
            "round_corners",
            &json!({ "objects": names, "radius_mm": 2.0 }),
        );
        assert!(!r.is_error, "{}", text(&r));
        assert!(text(&r).contains("Rounded 8 corners"), "{}", text(&r));
        let p = s.ed.doc.edit_path(0).unwrap();
        assert!(zigzag::bezier::path_corners(&p).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn add_outline_gives_a_shape_an_outline_to_set_up_on_its_own() {
        let mut s = Studio::with_file(None, None);
        ok(s.run_tool("add_svg", &json!({ "svg": BADGE })));
        let r = ok(s.run_tool(
            "add_outline",
            &json!({ "objects": ["bar", "stitchline"], "kind": "satin", "width_mm": 1.5, "color": "#ffb703" }),
        ));
        let added = r["added"].as_array().unwrap();
        assert_eq!(added.len(), 1, "{r}");
        assert_eq!(added[0]["name"], "bar (outline)");
        assert_eq!(added[0]["kind"], "satin");
        assert_eq!(added[0]["color"], "#ffb703");
        assert_eq!(added[0]["source"], "stroke");
        // Its thread and stitch type are its own.
        let r = ok(s.run_tool(
            "set_object",
            &json!({ "object": "bar (outline)", "kind": "run", "color": "#000000" }),
        ));
        assert_eq!(r["kind"], "run");
        let bar = s
            .ed.doc
            .shapes
            .iter()
            .find(|o| o.id.starts_with("bar"))
            .unwrap();
        assert_eq!(bar.part, zigzag::svg::Part::Fill);
        assert_eq!(
            (bar.params.kind, bar.color),
            (Some(Kind::Fill), [0xe6, 0x39, 0x46])
        );
        // One undo step takes the outline away again.
        let n = s.ed.doc.shapes.len();
        ok(s.run_tool("undo", &json!({})));
        ok(s.run_tool("undo", &json!({})));
        assert_eq!(s.ed.doc.shapes.len(), n - 1);

        // The menu's Add Outline does the same for the selection.
        let patch = s
            .ed.doc
            .shapes
            .iter()
            .position(|o| o.id.starts_with("patch"))
            .unwrap();
        s.select_index(Some(patch));
        s.run_action(crate::commands::Action::AddOutline);
        assert!(s.ws.status.starts_with("Added an outline"), "{}", s.ws.status);
        assert_eq!(s.sel_indices(), [patch], "the shape stays selected");
        assert_eq!(s.ed.doc.shapes[patch + 1].part, zigzag::svg::Part::Stroke);
        assert_eq!(s.ed.doc.shapes[patch + 1].params.kind, Some(Kind::Run));
        assert_eq!(s.outline_index(patch), Some(patch + 1));
        assert_eq!(
            s.outline_index(patch + 1),
            None,
            "an outline has none itself"
        );
        assert!(s.outline_on(patch) && !s.can_outline(patch));
        s.run_action(crate::commands::Action::AddOutline);
        assert!(
            s.ws.status.starts_with("Couldn't add an outline"),
            "{}",
            s.ws.status
        );

        // Deleting the shape (Delete, or an agent's delete_object) takes
        // its outline with it; one undo brings both back.
        let n = s.ed.doc.shapes.len();
        s.select_index(Some(patch));
        s.delete_selection();
        assert_eq!(s.ed.doc.shapes.len(), n - 2);
        assert!(s.ws.status.starts_with("Deleted patch"), "{}", s.ws.status);
        ok(s.run_tool("undo", &json!({})));
        assert_eq!(s.ed.doc.shapes.len(), n);
        ok(s.run_tool("add_outline", &json!({ "objects": "bar" })));
        let n = s.ed.doc.shapes.len();
        ok(s.run_tool("delete_object", &json!({ "object": "bar" })));
        assert_eq!(s.ed.doc.shapes.len(), n - 2);
        assert!(s.ed.doc.shapes.iter().all(|o| !o.id.starts_with("bar")));

        let r = s.run_tool("add_outline", &json!({ "objects": "stitchline" }));
        assert!(
            r.is_error && text(&r).contains("filled shape"),
            "{}",
            text(&r)
        );
        let r = s.run_tool("add_outline", &json!({ "objects": "ring", "width_mm": 0 }));
        assert!(r.is_error && text(&r).contains("width_mm"), "{}", text(&r));
    }

    /// The guide to the window is a tool like the rest: asked for by
    /// name, it answers, and changes nothing.
    #[test]
    fn the_guide_to_the_window_is_a_tool_that_only_reads() {
        let mut s = Studio::with_file(None, None);
        ok(s.run_tool("add_svg", &json!({ "svg": BADGE, "replace": true })));
        let (undo, modified) = (s.ed.undo.len(), s.ed.modified);
        let found = ok(s.run_tool("gui_guide", &json!({ "find": "break into columns" })));
        assert_eq!(found["menus"][0]["command"], "Stitch › Break into Columns", "{found}");
        assert!(
            found["by_hand"].as_array().unwrap().iter().any(|t| t["agent_tool"] == "break_into_columns"),
            "{found}"
        );
        let whole = ok(s.run_tool("gui_guide", &json!({})));
        assert!(whole["tools"].as_array().unwrap().len() > 20);
        assert!(s.run_tool("gui_guide", &json!({ "topic": "nothing" })).is_error);
        assert_eq!((s.ed.undo.len(), s.ed.modified), (undo, modified), "nothing changed");
        assert!(only_reads("gui_guide") && is_read_only_tool("gui_guide"));
        assert!(INSTRUCTIONS.contains("gui_guide"));
        let specs = tool_specs();
        let spec = specs.as_array().unwrap().iter().find(|t| t["name"] == "gui_guide").unwrap();
        assert_eq!(spec["annotations"]["readOnlyHint"], true);
        assert!(spec["inputSchema"]["properties"].get("terse").is_none());
    }

    #[test]
    fn tools_say_which_only_read() {
        let tools = tool_specs();
        let get = |n: &str| {
            tools
                .as_array()
                .unwrap()
                .iter()
                .find(|t| t["name"] == n)
                .unwrap()
                .clone()
        };
        assert_eq!(get("get_design")["annotations"]["readOnlyHint"], true);
        assert_eq!(get("render_preview")["annotations"]["readOnlyHint"], true);
        assert_eq!(get("delete_object")["annotations"]["destructiveHint"], true);
        assert_eq!(get("set_object")["annotations"]["readOnlyHint"], false);
    }

    #[test]
    fn rpc_runs_tool_calls_through_any_runner() {
        // The headless (stdio) server and the HTTP one share this.
        let mut s = Studio::with_file(None, None);
        let mut call = |name: String, args: Value| s.run_tool(&name, &args);
        let tools = tool_specs();
        let r = crate::mcp::handle_rpc(
            &json!({ "jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": { "name": "add_svg", "arguments": { "svg": BADGE } } }),
            &tools,
            INSTRUCTIONS,
            &mut call,
        )
        .unwrap();
        assert_eq!(r["id"], 7);
        assert_eq!(r["result"]["isError"], false);
        assert_eq!(s.ed.doc.shapes.len(), 4);
    }

    /// A panic inside a tool is a tool error, not a crash: the same guard
    /// the stitch planner has, on the agent boundary too.
    #[test]
    fn a_panicking_tool_is_an_error_not_a_crash() {
        let mut s = Studio::with_file(None, None);
        let r = s.run_tool_caught("__panic__", &json!({}));
        assert!(r.is_error, "{r:?}");
        assert!(text_of(&r).contains("panicked"), "{}", text_of(&r));
        // And through the dispatch agents actually use.
        let r = s.run_mcp_call("__panic__", &json!({}));
        assert!(r.is_error, "{r:?}");
        assert!(text_of(&r).contains("panicked"), "{}", text_of(&r));
    }

    /// What a panicking tool changed is rolled back, like an atomic
    /// batch's: the agent is told the call failed, so nothing it did
    /// should be left behind.
    #[test]
    fn a_panicking_tool_rolls_back_what_it_changed() {
        let mut s = Studio::with_file(None, None);
        s.run_tool("add_svg", &json!({ "svg": BADGE }));
        s.replan();
        let (name0, undo0, redo0, sel0, modified0) = (
            s.ed.doc.name.clone(),
            s.ed.undo.len(),
            s.ed.redo.len(),
            s.ed.selected,
            s.ed.modified,
        );
        let r = s.run_tool_caught("__panic__", &json!({ "mutate": true }));
        assert!(r.is_error, "{r:?}");
        assert_eq!(s.ed.doc.name, name0);
        assert_eq!(s.ed.undo.len(), undo0);
        assert_eq!(s.ed.redo.len(), redo0);
        assert_eq!(s.ed.selected, sel0);
        assert_eq!(s.ed.modified, modified0);
        // And the plan was rebuilt from the restored document.
        assert_eq!(s.ed.names.len(), s.ed.doc.shapes.len());
    }

    /// A panic can't leave `batching` set: it's put back to what it was,
    /// so a panicking batch doesn't break every later replan check.
    #[test]
    fn a_panicking_tool_restores_batching() {
        let mut s = Studio::with_file(None, None);
        s.ed.batching = true;
        let _ = s.run_tool_caught("__panic__", &json!({}));
        assert!(s.ed.batching, "restored to the pre-call value");
        s.ed.batching = false;
        let _ = s.run_tool_caught("__panic__", &json!({}));
        assert!(!s.ed.batching);
    }

    /// A tool that switched tabs before panicking can't be rolled back:
    /// the snapshot's document belongs to the other tab. Only `batching`
    /// is put back, and each tab keeps its own file.
    #[test]
    fn a_panicking_tab_switch_is_not_rolled_onto_the_wrong_doc() {
        let mut s = Studio::with_file(None, None);
        s.run_tool("add_svg", &json!({ "svg": BADGE }));
        s.replan();
        let r = s.run_tool_caught("__panic__", &json!({ "switch_tab": true }));
        assert!(r.is_error, "{r:?}");
        // The new tab is in front with its own empty document; the badge
        // stayed in the first tab's husk — the snapshot wasn't copied in.
        assert_eq!(s.tab_count(), 2);
        assert_eq!(s.active_tab(), 1);
        assert!(s.ed.doc.shapes.is_empty(), "live doc is the new tab's");
        assert_eq!(s.tabs.list[0].doc.shapes.len(), 4);
    }

    #[test]
    fn headless_startup_and_open_choose_the_same_machine_file_hoop() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="220mm" height="220mm" viewBox="0 0 220 220">
          <path id="frame_run" d="M5 5 H8 V215 H5 Z" stroke="#000" fill="none"/>
        </svg>"##;
        let plan = Document::from_svg(svg, "tall", None).unwrap().plan();
        let path = std::env::temp_dir().join(format!("zigzag-tall-{}.dst", std::process::id()));
        std::fs::write(&path, zigzag::formats::dst::write_dst(&plan)).unwrap();
        for startup in [true, false] {
            let mut s = Studio::with_file(None, None);
            s.ws.machines.current = Some("brother-innov-is-f580".into());
            s.prefs.limits.hoop_room = 8.0;
            s.start_on_machine();
            s.start_headless(startup.then(|| path.clone()), Some(0));
            if !startup {
                ok(s.run_tool("open_file", &json!({"path": path})));
            } else {
                assert!(s.ed.selected.is_some());
            }
            assert_eq!(s.ed.doc.settings.hoop, (130., 300.));
            assert_eq!(s.ed.limits.hoop_room, 8.);
            assert_eq!(s.ed.limits.longest_stitch, 12.);
            assert!(!s.ed.modified);
            assert!(!s.ed.dirty);
            let report = s.run_tool("check_design", &json!({}));
            assert!(!report.is_error && !text(&report).contains("too-big"), "{report:?}");
        }
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn headless_checks_use_saved_limits_and_the_selected_format() {
        let mut s = Studio::with_file(None, None);
        s.ws.machines.current = Some("brother-4x4".into());
        s.prefs.limits.hoop_room = 8.0;
        let path = std::env::temp_dir().join(format!("zigzag-limits-{}.svg", std::process::id()));
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="220mm" height="220mm" viewBox="0 0 220 220" data-zigzag="hoop=220x220">
          <path id="line_manual" d="M65 110 H77.05 89.1 101.15 113.2 125.25 137.3 149.35 155" stroke="#123672" fill="none"/>
        </svg>"##;
        std::fs::write(&path, svg).unwrap();
        let opened = ok(s.run_tool("open_file", &json!({ "path": path })));
        let _ = std::fs::remove_file(&path);
        assert_eq!(opened["document"]["check_limits_mm"]["hoop_room"], 8.0);
        let report = text(&s.run_tool("check_design", &json!({})));
        assert!(report.contains("too long") && report.contains("hoop's edge"), "{report}");
        ok(s.run_tool("set_document", &json!({"machine":"viking-designer-epic-3"})));
        assert_eq!(s.ed.limits.longest_stitch, 25.5);
        assert_eq!(text(&s.run_tool("check_design", &json!({}))), "No problems found.");
        ok(s.run_tool("undo", &json!({})));
        assert_eq!(s.ed.limits.longest_stitch, 12.0);
        ok(s.run_tool("redo", &json!({})));
        assert_eq!(s.ed.limits.longest_stitch, 25.5);
        ok(s.run_tool("new_document", &json!({})));
        s.ws.machines.current = Some("brother-4x4".into());
        ok(s.run_tool("switch_document", &json!({"index":0})));
        assert_eq!(s.ed.limits.longest_stitch, 12.0);
        assert_eq!(s.ed.limits.hoop_room, 8.0);
        assert!(text(&s.run_tool("check_design", &json!({}))).contains("too long"));
    }

    #[test]
    fn tool_open_and_switch_follow_the_app_machine_without_a_frame() {
        let mut s = Studio::with_file(None, None);
        s.ws.machines.current = Some("brother-skitch".into());
        let path = std::env::temp_dir().join(format!("zigzag-hoop-{}.svg", std::process::id()));
        std::fs::write(&path, BADGE).unwrap();
        let opened = s.run_tool("open_file", &json!({ "path": path }));
        let _ = std::fs::remove_file(path);
        let doc = &ok(opened)["document"];
        assert_eq!(doc["machine"]["id"], "brother-skitch");
        assert_eq!(doc["hoop"]["width_mm"], 100.0);
        assert_eq!(s.ed.doc.settings.machine, s.ed.stable.settings.machine);
        assert!(!s.ed.modified);

        ok(s.run_tool("new_document", &json!({})));
        s.ws.machines.current = Some("brother-5x7".into());
        ok(s.run_tool("switch_document", &json!({ "index": 0 })));
        assert_eq!(s.ed.doc.settings.machine.as_deref(), Some("brother-5x7"));
        assert_eq!(s.ed.doc.settings.hoop, (100.0, 100.0));
        assert!(!s.ed.modified);
    }

    #[test]
    fn tab_switching_mcp_tools_preserve_original_tab_redo_stack() {
        let mut s = Studio::with_file(None, None);
        s.run_tool_caught("add_svg", &json!({ "svg": BADGE }));
        s.replan();
        let n_before_undo = s.ed.doc.shapes.len();
        assert!(n_before_undo > 0);
        // Undo once so tab 0 has a non-empty redo stack.
        let r = s.run_tool_caught("undo", &json!({}));
        assert!(!r.is_error, "{r:?}");
        assert_eq!(s.ed.redo.len(), 1);
        assert_eq!(s.ed.doc.shapes.len(), 0);
        // Read-only and failing mutating calls must also preserve redo.
        assert!(!s.run_tool_caught("get_design", &json!({})).is_error);
        assert_eq!(s.ed.redo.len(), 1);
        assert!(
            s.run_tool_caught("set_object", &json!({ "object": "no_such_shape" }))
                .is_error
        );
        assert_eq!(s.ed.redo.len(), 1);
        // Opening a new tab via MCP must preserve tab 0's redo stack!
        let r = s.run_tool_caught("new_document", &json!({}));
        assert!(!r.is_error, "{r:?}");
        assert_eq!(s.active_tab(), 1);
        assert!(s.ed.redo.is_empty(), "new tab starts with an empty redo stack");
        // Switching back to tab 0 must restore its redo stack intact.
        let r = s.run_tool_caught("switch_document", &json!({ "index": 0 }));
        assert!(!r.is_error, "{r:?}");
        assert_eq!(s.active_tab(), 0);
        assert_eq!(s.ed.redo.len(), 1, "original tab's redo stack must survive tab switch");
        let r = s.run_tool_caught("redo", &json!({}));
        assert!(!r.is_error, "{r:?}");
        assert_eq!(s.ed.doc.shapes.len(), n_before_undo);
    }

    #[test]
    fn save_on_unsynced_document_preserves_redo_stack() {
        let dir = std::env::temp_dir().join(format!(
            "zigzag-save-redo-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("design.svg");

        let mut s = Studio::with_file(None, None);
        s.run_tool_caught("add_svg", &json!({ "svg": BADGE }));
        s.replan();
        // Make a second edit then undo it so redo has an entry.
        let r = s.run_tool_caught(
            "set_object",
            &json!({ "object": 0, "spacing_mm": 0.6 }),
        );
        assert!(!r.is_error, "{r:?}");
        let r = s.run_tool_caught("undo", &json!({}));
        assert!(!r.is_error, "{r:?}");
        assert_eq!(s.ed.redo.len(), 1);
        // Mutate an in-memory setting without syncing XML so `save` calls
        // `doc.sync()` and bumps `doc.rev()`.
        s.ed.doc.shapes[0].params.angle = Some(37.0);
        let rev_before = s.ed.doc.rev();
        let r = s.run_tool_caught("save", &json!({ "path": path.to_str().unwrap() }));
        assert!(!r.is_error, "{r:?}");
        assert_ne!(s.ed.doc.rev(), rev_before, "save should have synced unsynced settings");
        assert_eq!(
            s.ed.redo.len(),
            1,
            "save on a document with unsynced settings must preserve redo"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    const LEAF: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="80mm" height="40mm" viewBox="0 0 80 40">
        <rect id="leaf" x="5" y="5" width="50" height="14" fill="#2a9d8f"/>
        <path id="band" d="M5,30 L75,30" stroke="#e63946" stroke-width="2" fill="none"/>
    </svg>"##;

    fn object(s: &mut Studio, name: &str) -> Value {
        let d = ok(s.run_tool("get_design", &json!({})));
        d["objects"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["name"] == name)
            .unwrap_or_else(|| panic!("no {name}"))
            .clone()
    }

    #[test]
    fn agents_edit_an_appliques_stitches_and_its_stops_stay() {
        let mut s = Studio::with_file(None, None);
        ok(s.run_tool("add_svg", &json!({ "svg": LEAF, "replace": true })));
        ok(s.run_tool("set_object", &json!({ "object": "leaf", "kind": "applique" })));
        s.plan_now();
        let blocks = s.ed.design.blocks.len();
        // On top, its cover: the last of its steps, sewn after a stop.
        let top = ok(s.run_tool("get_stitches", &json!({ "object": "leaf" })));
        let runs = top["runs"].as_array().unwrap();
        assert_eq!(runs.len(), 1, "{}", top["needle_points"]);
        assert_eq!((runs[0]["run"].as_u64(), runs[0]["after_stop"].as_bool()), (Some(3), Some(true)));
        // With underlay, the placement line and the tack-down before it.
        let all = ok(s.run_tool("get_stitches", &json!({ "object": "leaf", "underlay": true })));
        let stops: Vec<bool> = all["runs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["after_stop"].as_bool() == Some(true))
            .collect();
        assert_eq!(stops, [false, true, true]);
        // A point of the cover moved, one of the placement line taken out.
        let k = runs[0]["stitches"][20][0].as_u64().unwrap();
        let o = ok(s.run_tool(
            "edit_stitches",
            &json!({ "object": "leaf", "edits": [
                { "op": "move", "run": 3, "point": k, "by_mm": [0.5, 0.5] },
                { "op": "delete", "run": 1, "point": 2 },
            ] }),
        ));
        assert_eq!(o["stitches_edited_by_hand"], true);
        let i = s.ed.names.iter().position(|n| n == "leaf").unwrap();
        assert_eq!(s.ed.doc.shapes[i].stitches.as_ref().unwrap().stops(), [false, true, true]);
        s.plan_now();
        assert_eq!(s.ed.design.blocks.len(), blocks, "the machine stops where it did");
        let again = ok(s.run_tool("get_stitches", &json!({ "object": "leaf", "underlay": true })));
        assert_eq!(again["runs"][2]["after_stop"], true);
        assert_eq!(again["runs"][0]["points"].as_u64().unwrap() + 1, all["runs"][0]["points"].as_u64().unwrap());
    }

    #[test]
    fn agents_lay_a_satins_stitches_and_break_it() {
        const BAR: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="40mm" height="20mm" viewBox="0 0 400 200">
            <rect id="bar" x="50" y="80" width="300" height="40" fill="#336699"/>
            <path id="line" d="M50 180H350" fill="none" stroke="#993333" stroke-width="4"/></svg>"##;
        let mut s = Studio::with_file(None, None);
        ok(s.run_tool("add_svg", &json!({ "svg": BAR, "replace": true })));
        let c = object(&mut s, "bar")["center_mm"].clone();
        let (cx, cy) = (c[0].as_f64().unwrap(), c[1].as_f64().unwrap());
        let across = |x: f64, lean: f64| json!([[cx + x - lean, cy - 2.5], [cx + x + lean, cy + 2.5]]);
        // Not while it's a fill.
        let lay = json!([across(-12.0, 1.0), across(0.0, 1.0), across(12.0, 1.0)]);
        let r = s.run_tool("set_object", &json!({ "object": "bar", "kind": "fill", "satin_directions_mm": lay }));
        assert!(r.is_error && text(&r).contains("isn't a filled shape sewn in satin"), "{}", text(&r));
        let undo = s.ed.undo.len();
        let o = ok(s.run_tool("set_object", &json!({ "object": "bar", "kind": "satin", "satin_directions_mm": lay })));
        assert_eq!(o["settings"]["satin_directions_mm"].as_array().map(Vec::len), Some(3), "{o}");
        assert_eq!(s.ed.undo.len(), undo + 1, "one step to undo");
        // How far a stitch across the bar runs along it (0.1 mm).
        let lean = |s: &mut Studio| {
            s.plan_now();
            let mut runs: Vec<f64> = s.ed.design.blocks[0]
                .runs
                .iter()
                .flat_map(|r| r.pts.windows(2))
                .filter(|w| (w[1].y - w[0].y).abs() > 30.0)
                .map(|w| (w[1].x - w[0].x) * (w[1].y - w[0].y).signum())
                .collect();
            runs.sort_by(f64::total_cmp);
            runs[runs.len() / 2]
        };
        let leans = lean(&mut s);
        assert!(leans > 8.0, "{leans}");
        // Broken in two, each half's stitches its own way.
        let o = ok(s.run_tool(
            "set_object",
            &json!({ "object": "bar", "satin_breaks_mm": [across(0.0, 0.0)], "satin_directions_mm": [across(-8.0, 1.0), across(8.0, -1.0)] }),
        ));
        assert_eq!(o["settings"]["satin_breaks_mm"].as_array().map(Vec::len), Some(1), "{o}");
        assert_eq!(object(&mut s, "bar")["settings"]["satin_directions_mm"], o["settings"]["satin_directions_mm"]);
        // What isn't across it is refused, and changes nothing.
        let was = s.ed.doc.to_svg().unwrap();
        for (key, line) in [("satin_directions_mm", json!([[[90, 90], [95, 95]]])), ("satin_breaks_mm", json!([[[cx, cy], [cx + 1.0, cy]]]))] {
            let r = s.run_tool("set_object", &json!({ "object": "bar", key: line }));
            assert!(r.is_error, "{key}");
        }
        for wrong in [json!([[1, 2]]), json!([[[1, 2], [3]]]), json!("across")] {
            let r = s.run_tool("set_object", &json!({ "object": "bar", "satin_directions_mm": wrong }));
            assert!(r.is_error && text(&r).contains("satin_directions_mm"), "{}", text(&r));
        }
        assert_eq!(s.ed.doc.to_svg().unwrap(), was);
        // Taken away, it's sewn as at first.
        let o = ok(s.run_tool("set_object", &json!({ "object": "bar", "satin_breaks_mm": null, "satin_directions_mm": [] })));
        assert!(o["settings"].get("satin_breaks_mm").is_none() && o["settings"].get("satin_directions_mm").is_none(), "{o}");
        let leans = lean(&mut s);
        assert!(leans.abs() < 5.0, "{leans}");
        // Its pattern and its threads.
        let o = ok(s.run_tool("set_object", &json!({ "object": "bar", "satin_style": "zigzag", "satin_threads": ["#ff0000", "#00ff00"] })));
        assert_eq!(o["settings"]["satin_style"], "zigzag");
        assert_eq!(o["settings"]["satin_threads"], json!(["#ff0000", "#00ff00"]));
        let o = ok(s.run_tool("set_object", &json!({ "object": "bar", "satin_style": null, "satin_threads": null })));
        assert!(o["settings"].get("satin_style").is_none() && o["settings"].get("satin_threads").is_none());
        let r = s.run_tool("set_object", &json!({ "object": "bar", "satin_threads": ["#ff0000"] }));
        assert!(r.is_error && text(&r).contains("satin_threads"));
    }

    #[test]
    fn agents_lay_a_fills_direction_line_and_take_it_away() {
        let mut s = Studio::with_file(None, None);
        ok(s.run_tool("add_svg", &json!({ "svg": LEAF, "replace": true })));
        let c = object(&mut s, "leaf")["center_mm"].clone();
        let (cx, cy) = (c[0].as_f64().unwrap(), c[1].as_f64().unwrap());
        // A line that bends: kept, and given back as it was laid.
        let bent = json!([[cx - 20.0, cy], [cx, cy - 4.0], [cx + 20.0, cy]]);
        let o = ok(s.run_tool("set_object", &json!({ "object": "leaf", "direction_mm": bent })));
        let line = o["settings"]["direction_mm"].as_array().expect("its line").clone();
        assert_eq!(line.len(), 3);
        assert!((line[1][1].as_f64().unwrap() - (cy - 4.0)).abs() < 0.02, "{line:?}");
        assert_eq!(object(&mut s, "leaf")["settings"]["direction_mm"], json!(line));
        let rows_bend = |s: &mut Studio| {
            // (Some stitch of its rows climbs: none does in rows at 0°.)
            let i = s.ed.names.iter().position(|n| n == "leaf").unwrap();
            s.plan_now();
            let top: Vec<P> = s
                .ed.design
                .shape_stitches_marked(i)
                .into_iter()
                .flat_map(|(run, of)| run.into_iter().zip(of))
                .filter(|(_, l)| *l == zigzag::edited::Layer::Top)
                .map(|(q, _)| q)
                .collect();
            top.windows(2).any(|w| {
                let v = w[1] - w[0];
                v.len() > 15.0 && v.y.abs() > 0.08 * v.len() && v.x.abs() > 2.0 * v.y.abs()
            })
        };
        assert!(rows_bend(&mut s), "its rows follow the line");
        // One with a point it curves through.
        let curved = json!([[cx - 20.0, cy], [cx, cy - 3.0, -6.0, 0.0, 6.0, 0.0], [cx + 20.0, cy]]);
        let o = ok(s.run_tool("set_object", &json!({ "object": "leaf", "direction_mm": curved })));
        assert_eq!(o["settings"]["direction_mm"][1].as_array().unwrap().len(), 6);
        // Two plain points are an angle, and no line.
        let o = ok(s.run_tool(
            "set_object",
            &json!({ "object": "leaf", "direction_mm": [[cx - 5.0, cy - 5.0], [cx + 5.0, cy + 5.0]] }),
        ));
        assert!(o["settings"].get("direction_mm").is_none());
        assert_eq!(o["settings"]["angle"], 45.0);
        // Follow Shape: down the middle of a straight bar is an angle too.
        let o = ok(s.run_tool("set_object", &json!({ "object": "leaf", "direction_mm": "follow" })));
        assert_eq!(o["settings"]["angle"], 0.0);
        // Arc: an arc across it, its ends and its middle.
        let o = ok(s.run_tool(
            "set_object",
            &json!({ "object": "leaf", "direction_mm": "arc" }),
        ));
        let arc = o["settings"]["direction_mm"].as_array().unwrap();
        assert_eq!(arc.len(), 3);
        assert_eq!(o["settings"]["angle"], 0.0);
        let middle_y = |o: &Value| o["settings"]["direction_mm"][1][1].as_f64().unwrap();
        let ends_y = arc[0][1].as_f64().unwrap();
        assert!(middle_y(&o) < ends_y, "up the canvas: {o}");
        // Again, the other way.
        let o = ok(s.run_tool(
            "set_object",
            &json!({ "object": "leaf", "direction_mm": "arc" }),
        ));
        assert!(
            middle_y(&o) > o["settings"]["direction_mm"][0][1].as_f64().unwrap(),
            "down: {o}"
        );
        // An angle set: the arc is laid again that way, not dropped.
        let o = ok(s.run_tool("set_object", &json!({ "object": "leaf", "angle": 30 })));
        assert_eq!(o["settings"]["angle"], 30.0);
        assert_eq!(o["settings"]["direction_mm"].as_array().map(Vec::len), Some(3), "{o}");
        ok(s.run_tool("set_object", &json!({ "object": "leaf", "angle": 0 })));
        // A peak, its point a corner; a wave, of five points.
        let o = ok(s.run_tool("set_object", &json!({ "object": "leaf", "direction_mm": "peak" })));
        let peak = o["settings"]["direction_mm"].as_array().unwrap();
        assert_eq!(peak.len(), 3);
        assert!(peak.iter().all(|q| q.as_array().unwrap().len() == 2), "corners: {o}");
        let o = ok(s.run_tool("set_object", &json!({ "object": "leaf", "direction_mm": "wave" })));
        assert_eq!(o["settings"]["direction_mm"].as_array().unwrap().len(), 5);
        assert_eq!(o["settings"]["angle"], 0.0);
        // And none: straight rows again.
        ok(s.run_tool("set_object", &json!({ "object": "leaf", "direction_mm": bent })));
        let o = ok(s.run_tool("set_object", &json!({ "object": "leaf", "direction_mm": [] })));
        assert!(o["settings"].get("direction_mm").is_none());
        assert!(!rows_bend(&mut s));
        // Only a fill has rows to lead.
        for bad in [json!("follow"), json!("arc"), json!("wave"), bent.clone()] {
            let r = s.run_tool("set_object", &json!({ "object": "band", "direction_mm": bad }));
            assert!(r.is_error && text(&r).contains("fill"), "{}", text(&r));
        }
        let r = s.run_tool("set_object", &json!({ "object": "leaf", "direction_mm": [[0, 0]] }));
        assert!(r.is_error);
    }

    #[test]
    fn agents_narrow_a_stroke_to_what_satin_sews() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="80mm" viewBox="0 0 60 80">
            <rect id="wide_satin" x="5" y="5" width="12" height="60" fill="#264653"/>
            <circle id="disc" cx="40" cy="30" r="14" fill="#264653"/></svg>"##;
        let mut s = Studio::with_file(None, None);
        ok(s.run_tool("add_svg", &json!({ "svg": svg, "replace": true })));
        assert_eq!(object(&mut s, "wide")["size_mm"][0], 12.0);
        let r = ok(s.run_tool("narrow_to_satin", &json!({ "objects": "wide" })));
        assert_eq!(r["narrowed"], 1);
        let w = r["objects"][0]["size_mm"][0].as_f64().unwrap();
        assert!(w > 6.0 && w < 8.5, "drawn in to a satin's width: {w}");
        // One undo step; and a shape that isn't a stroke says so.
        ok(s.run_tool("undo", &json!({})));
        assert_eq!(object(&mut s, "wide")["size_mm"][0], 12.0);
        let r = s.run_tool("narrow_to_satin", &json!({ "objects": "disc" }));
        assert!(r.is_error, "{}", text(&r));
    }

    #[test]
    fn agents_copy_objects_in_front_of_and_behind_their_originals() {
        let mut s = Studio::with_file(None, None);
        ok(s.run_tool("add_svg", &json!({ "svg": BADGE, "replace": true })));
        let names = |s: &mut Studio| -> Vec<String> {
            ok(s.run_tool("get_design", &json!({})))["objects"]
                .as_array()
                .unwrap()
                .iter()
                .map(|o| o["name"].as_str().unwrap().to_string())
                .collect()
        };
        assert_eq!(names(&mut s), ["patch", "ring", "bar", "stitchline"]);
        let ring = object(&mut s, "ring")["center_mm"].clone();
        // In front: where it is, sewn just after it.
        let r = ok(s.run_tool("duplicate_objects", &json!({ "objects": "ring", "order": "front" })));
        assert_eq!(r["added"][0]["center_mm"], ring);
        assert_eq!(names(&mut s), ["patch", "ring", "ring (2)", "bar", "stitchline"]);
        // In back: just before it.
        // In back: just before it. (Like-named objects are numbered in
        // the order they're sewn: the copy is the first of the two now.)
        let bar = s.ed.doc.shapes[3].uid;
        let r = ok(s.run_tool("duplicate_objects", &json!({ "objects": "bar", "order": "back" })));
        assert_eq!(r["added"][0]["index"], 3);
        assert_eq!(s.ed.doc.shapes[4].uid, bar);
        assert_eq!(names(&mut s), ["patch", "ring", "ring (2)", "bar", "bar (2)", "stitchline"]);
        // As before with no order: a step aside.
        let bar = object(&mut s, "bar")["center_mm"].clone();
        let r = ok(s.run_tool("duplicate_objects", &json!({ "objects": "bar" })));
        assert_eq!(names(&mut s).len(), 7);
        assert_eq!(r["added"][0]["center_mm"][0], bar[0].as_f64().unwrap() + 3.0);
        assert!(s.run_tool("duplicate_objects", &json!({ "objects": "bar", "order": "top" })).is_error);
    }

    #[test]
    fn agents_distort_an_outline_and_get_it_back() {
        let mut s = Studio::with_file(None, None);
        ok(s.run_tool("add_svg", &json!({ "svg": BADGE, "replace": true })));
        let points = |s: &mut Studio| -> usize {
            let p = ok(s.run_tool("get_path", &json!({ "object": "bar" })));
            p["subpaths"]
                .as_array()
                .unwrap()
                .iter()
                .map(|sp| sp["points"].as_array().unwrap().len())
                .sum()
        };
        let drawn = points(&mut s);
        assert!(object(&mut s, "bar").get("effect").is_none());
        let flat = object(&mut s, "bar")["size_mm"][1].as_f64().unwrap();
        // Ridges 2 mm high, three to a side: lengths are in mm.
        let r = ok(s.run_tool(
            "distort",
            &json!({ "objects": "bar", "effect": "zig-zag", "settings": { "size": 2, "ridges": 3, "points": "corner" } }),
        ));
        assert_eq!(r["on"], 1);
        assert_eq!(r["effect"], "zig-zag size=2 relative=0 ridges=3 points=corner");
        assert_eq!(object(&mut s, "bar")["effect"], r["effect"]);
        assert!(points(&mut s) >= drawn + 12, "{} from {drawn}", points(&mut s));
        let tall = object(&mut s, "bar")["size_mm"][1].as_f64().unwrap();
        assert!((tall - flat - 4.0).abs() < 0.3, "a 2 mm ridge each side of {flat}: {tall}");
        // A size is read back as it was given.
        let r = ok(s.run_tool("distort", &json!({ "objects": "bar", "effect": "zig-zag", "settings": { "size": 0.6 } })));
        assert_eq!(r["effect"], "zig-zag size=0.6 relative=0 ridges=4 points=smooth");
        // Another in its place, with its usual settings for the rest.
        let r = ok(s.run_tool("distort", &json!({ "objects": "bar", "effect": "roughen", "settings": { "seed": 7 } })));
        assert_eq!(r["effect"], "roughen size=3 relative=1 detail=4 points=smooth seed=7");
        let r = ok(s.run_tool(
            "distort",
            &json!({ "objects": ["bar", "ring"], "effect": "transform", "settings": { "move_h": 5, "rotate": 10 }, "together": true }),
        ));
        assert_eq!(r["on"], 2);
        assert!(r["effect"].as_str().unwrap().contains("move-h=5 "), "{}", r["effect"]);
        // Off again: the outline as drawn.
        let r = ok(s.run_tool("distort", &json!({ "objects": ["bar", "ring"], "effect": "none" })));
        assert_eq!(r["removed_from"], 2);
        assert_eq!(points(&mut s), drawn);
        assert!(object(&mut s, "bar").get("effect").is_none());
        // What it doesn't take, it says.
        let r = s.run_tool("distort", &json!({ "objects": "bar", "effect": "twist", "settings": { "size": 2 } }));
        assert!(r.is_error && text(&r).contains("angle"), "{}", text(&r));
        assert!(s.run_tool("distort", &json!({ "objects": "bar", "effect": "melt" })).is_error);
        // (A count that isn't one is said, not read as the usual count.)
        for wrong in [json!({ "copies": 2.5 }), json!({ "copies": -1 }), json!({ "seed": -3 })] {
            let r = s.run_tool("distort", &json!({ "objects": "bar", "effect": "transform", "settings": wrong }));
            assert!(r.is_error && text(&r).contains("whole number"), "{wrong}: {}", text(&r));
        }
        assert!(object(&mut s, "bar").get("effect").is_none(), "and nothing is put on it");
        let r = ok(s.run_tool("distort", &json!({ "objects": "bar", "effect": "transform", "settings": { "copies": 2.0 } })));
        assert!(r["effect"].as_str().unwrap().contains(" copies=2 "), "{}", r["effect"]);
    }

    #[test]
    fn agents_read_and_edit_an_objects_needle_points() {
        let mut s = Studio::with_file(None, None);
        ok(s.run_tool("add_svg", &json!({ "svg": LEAF, "replace": true })));
        let read = |s: &mut Studio, more: Value| {
            let mut a = json!({ "object": "leaf" });
            a.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            ok(s.run_tool("get_stitches", &a))
        };
        // The stitching on top, numbered among all its run's points.
        let top = read(&mut s, json!({}));
        assert_eq!(top["edited_by_hand"], false);
        let n = |v: &Value, k: &str| v["needle_points"][k].as_u64().unwrap() as usize;
        assert!(n(&top, "top") > 100 && n(&top, "underlay") > 10, "{}", top["needle_points"]);
        let given = top["runs"][0]["stitches"].as_array().unwrap().clone();
        assert_eq!(given.len(), n(&top, "top").min(800));
        assert!(given.iter().all(|q| q.as_array().unwrap().len() == 3));
        assert!(given[0][0].as_u64().unwrap() as usize > n(&top, "underlay"), "underlay is sewn first");
        // With its underlay: marked.
        let all = read(&mut s, json!({ "underlay": true }));
        let first = &all["runs"][0]["stitches"][0];
        assert_eq!((first[0].as_u64(), first[3].as_str()), (Some(1), Some("underlay")));
        // Round a spot.
        let (k, x, y) = (given[40][0].as_u64().unwrap(), given[40][1].as_f64().unwrap(), given[40][2].as_f64().unwrap());
        let near = read(&mut s, json!({ "near_mm": [x, y], "radius_mm": 1.5 }));
        let round = near["runs"][0]["stitches"].as_array().unwrap();
        assert!(!round.is_empty() && round.len() < 40, "{}", round.len());
        assert!(round.iter().any(|q| q[0].as_u64() == Some(k)));

        // One moved: the object is sewn as edited from then on.
        let undo = s.ed.undo.len();
        let o = ok(s.run_tool(
            "edit_stitches",
            &json!({ "object": "leaf", "edits": [{ "op": "move", "point": k, "by_mm": [0.6, -0.4] }] }),
        ));
        assert_eq!(o["stitches_edited_by_hand"], true);
        assert_eq!(s.ed.undo.len(), undo + 1);
        let now = read(&mut s, json!({ "near_mm": [x + 0.6, y - 0.4], "radius_mm": 0.2 }));
        assert_eq!(now["edited_by_hand"], true);
        let moved = &now["runs"][0]["stitches"][0];
        assert_eq!(moved[0].as_u64(), Some(k));
        assert!((moved[1].as_f64().unwrap() - (x + 0.6)).abs() < 0.06, "{moved}");
        assert_eq!(n(&now, "underlay"), n(&top, "underlay"), "the underlay is kept as it was");
        // One put in after it, half way to the next, and one taken out.
        ok(s.run_tool("edit_stitches", &json!({ "object": "leaf", "edits": [{ "op": "insert", "after": k }] })));
        assert_eq!(n(&read(&mut s, json!({})), "top"), n(&top, "top") + 1);
        ok(s.run_tool(
            "edit_stitches",
            &json!({ "object": "leaf", "edits": [{ "op": "delete", "point": k + 1 }, { "op": "delete", "run": 1, "point": 1 }] }),
        ));
        let after = read(&mut s, json!({}));
        assert_eq!((n(&after, "top"), n(&after, "underlay")), (n(&top, "top"), n(&top, "underlay") - 1));
        // What can't be done says why, and changes nothing.
        let r = s.run_tool("edit_stitches", &json!({ "object": "leaf", "edits": [{ "op": "move", "point": 99999, "by_mm": [1, 0] }] }));
        assert!(r.is_error && text(&r).contains("edit 1"), "{}", text(&r));
        assert!(s.run_tool("edit_stitches", &json!({ "object": "leaf" })).is_error);
        // Discarded: its stitches are its shape's and settings' again.
        let o = ok(s.run_tool("edit_stitches", &json!({ "object": "leaf", "discard": true })));
        assert!(o.get("stitches_edited_by_hand").is_none());
        let back = read(&mut s, json!({}));
        assert_eq!(back["edited_by_hand"], false);
        assert_eq!(back["runs"], top["runs"]);
        assert!(s.run_tool("edit_stitches", &json!({ "object": "leaf", "discard": true })).is_error);
        // Text has letters, not stitches of its own to move.
        ok(s.run_tool("add_text", &json!({ "text": "Hi" })));
        let r = s.run_tool("get_stitches", &json!({ "object": "Hi" }));
        assert!(r.is_error && text(&r).contains("create_outlines"), "{}", text(&r));
        // A point isn't moved out of any hoop's reach, and a call takes
        // 2,000 edits at most: neither changes anything.
        let undo = s.ed.undo.len();
        let r = s.run_tool("edit_stitches", &json!({ "object": "leaf", "edits": [{ "op": "move", "run": 1, "point": 1, "to_mm": [20000, 0] }] }));
        assert!(r.is_error && text(&r).contains("to_mm"), "{}", text(&r));
        let r = s.run_tool("edit_stitches", &json!({ "object": "leaf", "edits": [{ "op": "move", "run": 1, "point": 1, "by_mm": [9000, 0] }, { "op": "move", "run": 1, "point": 1, "by_mm": [9000, 0] }] }));
        assert!(r.is_error && text(&r).contains("edit 2"), "{}", text(&r));
        let many: Vec<Value> = (0..2001).map(|_| json!({ "op": "move", "run": 1, "point": 1, "by_mm": [0, 0] })).collect();
        let r = s.run_tool("edit_stitches", &json!({ "object": "leaf", "edits": many }));
        assert!(r.is_error && text(&r).contains("2000"), "{}", text(&r));
        assert_eq!(s.ed.undo.len(), undo);
    }

    #[test]
    fn agent_path_rejects_bad_tilde_paths_and_save_does_not_create_dir_on_error() {
        let mut s = Studio::with_file(None, None);
        let dir = std::env::temp_dir().join(format!(
            "zigzag-exports-nocreate-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        let _ = std::fs::remove_dir_all(&dir);
        s.prefs.exports_folder = Some(dir.clone());
        for bad in ["~", "~/", "~//etc/passwd", "~/../escape.svg"] {
            assert!(s.agent_path(bad).is_err(), "must reject {bad}");
        }
        // Invalid extension on save must fail BEFORE creating the exports folder.
        let r = s.run_tool("save", &json!({ "path": "sub/design.pes" }));
        assert!(r.is_error, "expected save error for .pes");
        assert!(!dir.exists(), "failed save must not create exports dir");

        // Passing `link_mm` without `link` must return an error rather than being silently dropped.
        let r = s.run_tool("add_text", &json!({ "text": "Hi", "link_mm": 4.0 }));
        assert!(r.is_error, "expected error for link_mm without link");
    }
}

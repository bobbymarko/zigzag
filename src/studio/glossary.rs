//! The glossary: every tool in the tool strip and every stitch type, with
//! what it's for and how to use it, in the words the website's tool
//! glossary (zigzag.diy/guides/tools/) is built from.
//!
//! It's kept here, beside the tools, so it can't fall behind them: the
//! matches below have no catch-all, so a new tool or stitch type doesn't
//! build until it's described; the tests check the names and keys against
//! the tool strip and the menus; and `docs/glossary.json`, which the site
//! reads, is checked against this file (`UPDATE_GLOSSARY=1 cargo test
//! --features gui glossary` writes it afresh).
//!
//! The text is plain, with three marks the site turns into keys:
//! `{alt}` (Option on a Mac, Alt elsewhere), `{cmd}` (⌘ or Ctrl) and
//! `{Shift}`, `{Esc}` and the like for any other key; and `**…**` for the
//! name of something on screen.

use crate::app::Tool;
use crate::icons::Icon;
use zigzag::params::Kind;

/// One tool: what the glossary says about it.
pub struct ToolEntry {
    pub tool: Tool,
    /// As the tool strip names it.
    pub name: &'static str,
    /// Its key, as the tool strip shows it ("" for none).
    pub key: &'static str,
    /// The slot in the tool strip it shares, if it shares one.
    pub group: Option<&'static str>,
    /// What it's for, in a sentence.
    pub summary: &'static str,
    /// How to use it, a sentence each.
    pub how: &'static [&'static str],
}

/// The tool strip's tools, top to bottom, each group's in its flyout's
/// order.
pub const TOOLS: [Tool; 29] = [
    Tool::Select,
    Tool::Direct,
    Tool::Lasso,
    Tool::Hand,
    Tool::Pen,
    Tool::Curvature,
    Tool::Column,
    Tool::AddAnchor,
    Tool::DeleteAnchor,
    Tool::Anchor,
    Tool::Brush,
    Tool::Pencil,
    Tool::Blob,
    Tool::PaintBucket,
    Tool::Smooth,
    Tool::PathEraser,
    Tool::Join,
    Tool::Shape,
    Tool::Rotate,
    Tool::ShapeBuilder,
    Tool::Eraser,
    Tool::Scissors,
    Tool::Knife,
    Tool::Angle,
    Tool::Gradient,
    Tool::Eyedropper,
    Tool::Measure,
    Tool::Text,
    Tool::TypeOnPath,
];

const SELECTION: Option<&str> = Some("Direct Selection Tools");
const PEN: Option<&str> = Some("Pen Tools");
const BRUSH: Option<&str> = Some("Brush Tools");
const BUILD: Option<&str> = Some("Shape Builder Tools");
const SAMPLE: Option<&str> = Some("Eyedropper Tools");
const TYPE: Option<&str> = Some("Type Tools");

pub fn tool(t: Tool) -> ToolEntry {
    let (name, key, group, summary, how): (_, _, _, _, &'static [&'static str]) = match t {
        Tool::Select => (
            "Select",
            "V",
            None,
            "Pick whole objects to move, resize, turn or change.",
            &[
                "Click an object to select it; {Shift}-click to add another, or take one away.",
                "Drag a box around objects to select them all.",
                "Drag a selected object to move it. Drag a handle on its box to resize it, or just outside a corner to turn it.",
                "Double-click a group to work inside it; double-click empty canvas to come back out. Double-click lettering to edit its text.",
                "Double-click any other object to edit its stitches (see Direct Selection); {Esc} comes back out.",
                "Double-click a selected fill's yellow direction line to edit it with the Fill Angle tool.",
                "A connection between two objects lights up under the pointer. Click it, then drag one of its points, or a stretch of it for a new point. Double-click a point to take it out.",
            ],
        ),
        Tool::Direct => (
            "Direct Selection",
            "A",
            SELECTION,
            "Change the shape of an object, point by point.",
            &[
                "Click an object to see its points. Drag a point, or a curve's handle, to reshape it.",
                "Drag a segment between two points to move it.",
                "{Shift}-click to select more than one point, then drag them together.",
                "Drag from empty canvas to select the points in a box. {Shift} adds to the selection; {alt} takes away from it.",
                "Hold {cmd} and drag from a corner point to pull out both its handles, or from a point that has one to pull out the other. {cmd}-click a point to switch it between a corner and a curve.",
                "A selected fill's direction line, and the green connection the thread arrives by, are paths too: reshape them the same way. A connection's two ends stay put. A satin's yellow stitch directions are taken by an end, to tilt one, or by the middle. **Add Line** in the **Stitch** panel places a new direction in the widest gap and selects it for you.",
                "While points of the outline are picked, the direction line and the connection are out of the way: click the object, or off it, and they're back. With **View › Editable Stitch Direction** or **View › Editable Connections** off they're drawn still, and the pointer goes through them to the shape.",
                "**Stitch › Edit Stitches**, or a double-click on an object, shows its needle points instead, the rest of the design dimmed. Drag one to move it, {Delete} takes the picked ones out, and the Add and Delete Anchor Point tools and the Lasso work on them too. {Esc}, or a double-click off the object, when done.",
                "The points shown are the stitching on top. Tick **Underlay** in the bar above the canvas to edit the underlay and the thread carried under the object as well.",
                "An object with edited stitches is sewn as you left them, and has a blue mark in Layers. Changing its shape or a stitch setting makes its stitches again; **Stitch › Discard Stitch Edits** does so on purpose.",
            ],
        ),
        Tool::Lasso => (
            "Lasso",
            "Q",
            SELECTION,
            "Draw a loop round points or objects to select them.",
            &[
                "Draw a loop: whatever it goes round is selected.",
                "{Shift} adds to the selection; {alt} takes away from it.",
                "Catch part of one object and just those points are selected, ready to move with Direct Selection.",
            ],
        ),
        Tool::Hand => (
            "Hand",
            "H",
            None,
            "Move your view of the design around.",
            &[
                "Drag the canvas to look at another part of it.",
                "With any tool, hold {Space} and drag to do the same.",
            ],
        ),
        Tool::Pen => (
            "Pen",
            "P",
            PEN,
            "Draw shapes and lines precisely, point by point.",
            &[
                "Click for a corner point. Click and drag for a smooth curve.",
                "Hold {Shift} as you click to keep the line straight across, straight up or at 45°.",
                "Click the first point again to close the shape: closed shapes can be filled.",
                "Press {Return} or {Esc} to end an open line.",
                "With a path selected, click its outline to add a point, or a point to take it out.",
            ],
        ),
        Tool::Curvature => (
            "Curvature",
            "Shift+`",
            PEN,
            "Draw smooth curves by clicking, with no handles to pull.",
            &[
                "Click points and the curve runs smoothly through them.",
                "Hold {Shift} as you click to put the next point straight across, straight up or at 45° from the last.",
                "{alt}-click for a sharp corner. Double-click a point to change it between smooth and corner.",
                "Drag a point and the whole curve follows.",
                "Click the first point to close the shape, or press {Return} to end the line.",
                "With a path selected: drag its points, double-click one to change it, click its outline to add a point, and press {Delete} to take the picked one out.",
                "Click an end of an open path, then click on: the path goes on from there. Click its other end to close it.",
            ],
        ),
        Tool::Column => (
            "Satin Column",
            "Shift+P",
            PEN,
            "Draw a satin as a ladder: its two edges, and the way its stitches lean.",
            &[
                "Click one edge of the column, then the other, and go on down it pair by pair.",
                "Each pair is a rung: a stitch lies along it, and the stitches between turn from one rung to the next.",
                "On Windows and Linux the clicks are Wilcom's and Hatch's: click for a corner point, right-click (or {alt}-click) for a curve point.",
                "On a Mac they're Embrilliance's: click for a curve point, {alt}-click or Control-click for a corner; a right-click ends the column.",
                "Hold {Shift} as you click to put a point square across from its partner, or straight on down its edge (in 45° steps).",
                "Drag a point to move it. Double-click it to turn it between corner and curve.",
                "Press {Return} to end the column. Afterwards, Direct Selection moves a rung's ends or an edge's points.",
            ],
        ),
        Tool::AddAnchor => (
            "Add Anchor Point",
            "+",
            PEN,
            "Add a point to a path.",
            &["Click a selected path's outline to add a point there."],
        ),
        Tool::DeleteAnchor => (
            "Delete Anchor Point",
            "-",
            PEN,
            "Take a point out of a path.",
            &["Click a point of a selected path to take it out. The path closes the gap."],
        ),
        Tool::Anchor => (
            "Anchor Point",
            "Shift+C",
            PEN,
            "Change points between sharp corners and smooth curves.",
            &[
                "Click a smooth point to make it a corner.",
                "Drag from a corner to pull out handles and make it smooth.",
                "Drag a segment to bend it, or a handle to move it on its own.",
            ],
        ),
        Tool::Brush => (
            "Brush",
            "B",
            BRUSH,
            "Paint a line freehand; it comes out smooth, sewn as satin or a running stitch.",
            &[
                "Drag to paint. The wobble of your hand is smoothed out; sharp turns stay sharp.",
                "Hold {alt} as you start for a straight line; add {Shift} to keep it straight across, straight up or at 45°.",
                "Set the line's width and its stitch in the bar above the canvas.",
                "End where you began to close the shape.",
            ],
        ),
        Tool::Pencil => (
            "Pencil",
            "",
            BRUSH,
            "Draw a shape freehand; it comes out smooth and filled.",
            &[
                "Drag to draw. The wobble of your hand is smoothed out; sharp turns stay sharp.",
                "With Fill (the bar above the canvas) what you draw is a filled shape, closed for you if you don't close it; with Line, a running stitch.",
                "Hold {alt} as you start for a straight line.",
            ],
        ),
        Tool::Blob => (
            "Blob Brush",
            "Shift+B",
            BRUSH,
            "Paint a filled shape, like colouring in.",
            &[
                "Drag to paint a filled shape in the selection's thread.",
                "Paint over a fill in the same thread and the two become one shape.",
                "{[} and {]} make the brush smaller and bigger.",
            ],
        ),
        Tool::Smooth => (
            "Smooth",
            "",
            BRUSH,
            "Take the wobble out of a path.",
            &["Select a path, then drag along it. Go over it again for smoother still."],
        ),
        Tool::PathEraser => (
            "Path Eraser",
            "",
            BRUSH,
            "Rub out part of a path.",
            &[
                "Select a path, then drag across the part you don't want.",
                "Use Object › Pathfinder › Divide to separate the remaining sections of a line or curve.",
                "Drag across both edges of a satin column to separate the pieces immediately.",
            ],
        ),
        Tool::Join => (
            "Join",
            "",
            BRUSH,
            "Join two loose ends of a line.",
            &["Scrub back and forth between two open ends to join them."],
        ),
        Tool::Shape => (
            "Shapes",
            "M",
            None,
            "Draw a rectangle, ellipse, polygon, star or line.",
            &[
                "Drag to draw from a corner; hold {alt} to draw from the centre, {Shift} for a square or circle.",
                "While drawing a polygon or star, {↑} and {↓} add or take away sides or points.",
                "Click without dragging to type an exact size.",
                "Press and hold the tool, or right-click it, to pick another shape: Rectangle ({M}), Ellipse ({L}), Polygon, Star or Line ({\\}).",
            ],
        ),
        Tool::Rotate => (
            "Rotate",
            "Shift+R",
            None,
            "Turn the selection round a point you choose.",
            &[
                "Drag anywhere to turn the selection about its centre. {Shift} turns in 45° steps.",
                "Click first to move the point it turns around.",
                "Hold {alt} as you let go to keep the original and add a turned copy. Then {cmd}{D} repeats it: a quick way to make a ring.",
                "Double-click the tool for an exact angle.",
            ],
        ),
        Tool::ShapeBuilder => (
            "Shape Builder",
            "Shift+M",
            BUILD,
            "Make one shape out of overlapping ones.",
            &[
                "Select the overlapping shapes, then drag across the parts you want joined.",
                "Click one part to make it a shape of its own.",
                "Hold {alt} and drag across a part to take it away.",
            ],
        ),
        Tool::PaintBucket => (
            "Paint Bucket",
            "Shift+K",
            BRUSH,
            "Fill an area that shapes or lines enclose, as a new shape.",
            &[
                "Click inside an outline (a face inside a traced head) to make a filled shape of the area it encloses.",
                "What lies inside it, an eye say, is left out as a hole; set the new shape's stitch in the Stitch panel.",
                "Close gaps in the bar keeps the fill in where the outline has a small break; Overlap runs it under the outline.",
            ],
        ),
        Tool::Knife => (
            "Knife",
            "K",
            BUILD,
            "Cut shapes, open paths and satin columns into pieces.",
            &[
                "Draw a cut right across a shape or line. For a satin column, cross both edges.",
                "Hold {alt} as you start for a straight cut.",
                "With shapes selected it cuts only those; with nothing selected, anything it crosses.",
            ],
        ),
        Tool::Eraser => (
            "Eraser",
            "Shift+E",
            BUILD,
            "Rub out part of shapes and lines.",
            &[
                "Drag over what you want gone: fills lose that area, lines are cut where it passes.",
                "Use Object › Pathfinder › Divide to separate the remaining sections of a line or curve.",
                "Drag across both edges of a satin column to separate the pieces immediately.",
                "With shapes selected it rubs out only those; with nothing selected, anything under it.",
                "Hold {alt} as you start to rub out everything inside a box.",
                "{[} and {]} make the eraser smaller and bigger.",
            ],
        ),
        Tool::Scissors => (
            "Scissors",
            "",
            BUILD,
            "Cut a path at a point.",
            &[
                "Click a line to cut it in two there: the second piece is sewn straight after the first.",
                "Click either edge of an open satin column to split both edges together.",
                "Click a closed shape's outline to open it there, so a run around it starts and ends at that point.",
            ],
        ),
        Tool::Angle => (
            "Fill Angle",
            "G",
            None,
            "Set the direction a fill's stitches run.",
            &[
                "Select a fill, then drag across it in the direction you want the stitches to go.",
                "For a single satin fill in Column mode the tool becomes Stitch Direction or Virtual Divisions. Click the satin to place a straight line or drag across it to set the angle. A division parts the shape where the stitches should turn sharply.",
                "Its line has a point at each end and one in its middle. Drag an end to turn the line, or the middle to bend it: the rows follow it, along a leaf, round a bend, in waves. Click the line for another point.",
                "The line is a path. Direct Selection and the Pen's tools edit it too. In the Stitch panel, the Row Shape menu at the end of the Angle row lays it for you: down the middle of the shape (Follow Shape), or from side to side as an arc, a peak or a wave. Flip turns it over.",
                "{Shift} keeps the drag to 15° steps. {Esc} when you're done.",
                "Stitches that follow the shape's direction, like the length of a leaf, catch the light better.",
            ],
        ),
        Tool::Gradient => (
            "Gradient",
            "",
            None,
            "Fade a fill to bare fabric, or blend it through several threads.",
            &[
                "Choose the tool with a fill selected, or click a fill with it, to give it a gradient. It starts as the fill's own thread, fading to nothing.",
                "Drag across the fill to aim it: the colors go the way you drag. The stitches run across that, so their direction turns with it.",
                "Its colors are along a line. Click the line to add one, drag one to move it, or drag it off the line (or press {Delete}) to remove it.",
                "Double-click a color to choose its thread. None makes it bare fabric.",
                "Drag either end of the line to turn it. {Shift} keeps it to 15° steps. {Esc} when you're done.",
            ],
        ),
        Tool::Eyedropper => (
            "Eyedropper",
            "E",
            SAMPLE,
            "Give the selection another object's thread and stitch settings.",
            &[
                "Select what you want to change, then click the object whose look you want.",
                "{Shift}-click to take only the thread colour.",
                "{alt}-click to go the other way: the object you click takes the selection's look.",
            ],
        ),
        Tool::Measure => (
            "Measure",
            "I",
            SAMPLE,
            "Measure distances and angles on your design.",
            &[
                "Drag between two points to read the distance, the angle, and the width and height.",
                "The ends snap to points and edges. {Shift} keeps to 45° steps.",
                "Measuring never changes your design.",
            ],
        ),
        Tool::Text => (
            "Type",
            "T",
            TYPE,
            "Add lettering.",
            &[
                "Click where the text should go, and type. {Return} starts a new line; {Esc} finishes.",
                "Click lettering to edit it.",
                "Click an open line to set your text along it. It lights up first; with text on it, it's no longer sewn. Hold {alt} to put ordinary text there.",
                "To go round a closed shape, use **Type on a Path**, or select the shape first, then click it.",
                "Choose the font and size in the **Lettering** panel. Keep letters at least 5 mm tall to sew clearly.",
            ],
        ),
        Tool::TypeOnPath => (
            "Type on a Path",
            "",
            TYPE,
            "Add lettering along a path.",
            &[
                "Click a path, or a shape's edge, and type. The text starts where you click; the path itself is no longer sewn.",
                "Then, with **Select**, drag the brackets at the text's start and end to set where it begins and ends. Letters that don't fit between them aren't sewn.",
                "Drag the bracket in the middle to slide the text along the path, or across the path to put it on the other side. Hold {cmd} to only slide it.",
            ],
        ),
    };
    ToolEntry {
        tool: t,
        name,
        key,
        group,
        summary,
        how,
    }
}

/// The icon a tool shows in the tool strip (the shapes' slot: the
/// rectangle's, its first).
pub fn icon(t: Tool) -> Icon {
    match t {
        Tool::Select => Icon::Select,
        Tool::Direct => Icon::Direct,
        Tool::Lasso => Icon::Lasso,
        Tool::Hand => Icon::Hand,
        Tool::Pen => Icon::Pen,
        Tool::Curvature => Icon::Curvature,
        Tool::Column => Icon::Column,
        Tool::AddAnchor => Icon::PenAdd,
        Tool::DeleteAnchor => Icon::PenDelete,
        Tool::Anchor => Icon::AnchorPoint,
        Tool::Brush => Icon::Brush,
        Tool::Pencil => Icon::Pencil,
        Tool::Blob => Icon::BlobBrush,
        Tool::Smooth => Icon::Smooth,
        Tool::PathEraser => Icon::PathEraser,
        Tool::Join => Icon::Join,
        Tool::Shape => Icon::ShapeRect,
        Tool::Rotate => Icon::RotateTool,
        Tool::ShapeBuilder => Icon::ShapeBuilder,
        Tool::PaintBucket => Icon::PaintBucket,
        Tool::Knife => Icon::Knife,
        Tool::Scissors => Icon::Scissors,
        Tool::Eraser => Icon::Eraser,
        Tool::Angle => Icon::Angle,
        Tool::Gradient => Icon::Gradient,
        Tool::Eyedropper => Icon::Eyedropper,
        Tool::Measure => Icon::Measure,
        Tool::Text => Icon::Text,
        Tool::TypeOnPath => Icon::TypeOnPath,
    }
}

/// The size of the box icons are exported in: the tool strip's, near
/// enough, so their lines are as heavy as there.
const ICON_SIDE: f32 = 24.0;

/// An icon as SVG, drawn by `icons::paint` itself (its shapes, written
/// out), in `currentColor`.
pub fn icon_svg(i: Icon) -> String {
    use eframe::egui::{self, Color32, Rect, Shape, StrokeKind, epaint::ColorMode};
    let ctx = egui::Context::default();
    let out = ctx.run_ui(egui::RawInput::default(), |ui| {
        let p = ui.ctx().layer_painter(egui::LayerId::background());
        let r = Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::splat(ICON_SIDE));
        crate::icons::paint(&p, r, i, Color32::BLACK);
    });
    // (Nothing is drawn, so the font atlas egui made is let go.)
    let mut out = out;
    out.textures_delta.clear();
    let n = |v: f32| {
        let s = format!("{:.2}", v);
        let s = s.trim_end_matches('0').trim_end_matches('.');
        if s == "-0" { "0".to_string() } else { s.to_string() }
    };
    let pts = |v: &[egui::Pos2]| {
        v.iter()
            .map(|p| format!("{},{}", n(p.x), n(p.y)))
            .collect::<Vec<_>>()
            .join(" ")
    };
    let paint = |fill: bool, width: f32| {
        let f = if fill { "currentColor" } else { "none" };
        if width > 0.0 {
            format!(r#"fill="{f}" stroke="currentColor" stroke-width="{}""#, n(width))
        } else {
            format!(r#"fill="{f}""#)
        }
    };
    let path_width = |s: &egui::epaint::PathStroke| match s.color {
        ColorMode::Solid(c) if c.a() > 0 => s.width,
        _ => 0.0,
    };
    let mut body = String::new();
    let add = |s: &Shape, body: &mut String| match s {
        Shape::Path(p) => {
            let tag = if p.closed { "polygon" } else { "polyline" };
            let fill = p.closed && p.fill.a() > 0;
            body.push_str(&format!(
                r#"<{tag} points="{}" {}/>"#,
                pts(&p.points),
                paint(fill, path_width(&p.stroke))
            ));
        }
        Shape::LineSegment { points, stroke } => body.push_str(&format!(
            r#"<line x1="{}" y1="{}" x2="{}" y2="{}" {}/>"#,
            n(points[0].x),
            n(points[0].y),
            n(points[1].x),
            n(points[1].y),
            paint(false, stroke.width)
        )),
        Shape::Circle(c) => body.push_str(&format!(
            r#"<circle cx="{}" cy="{}" r="{}" {}/>"#,
            n(c.center.x),
            n(c.center.y),
            n(c.radius),
            paint(c.fill.a() > 0, if c.stroke.color.a() > 0 { c.stroke.width } else { 0.0 })
        )),
        Shape::Rect(r) => {
            let w = if r.stroke.color.a() > 0 { r.stroke.width } else { 0.0 };
            // (Where its outline is drawn: inside the rectangle, outside, or on it.)
            let rect = match r.stroke_kind {
                StrokeKind::Inside => r.rect.shrink(w / 2.0),
                StrokeKind::Outside => r.rect.expand(w / 2.0),
                StrokeKind::Middle => r.rect,
            };
            let rx = r.corner_radius.nw as f32;
            body.push_str(&format!(
                r#"<rect x="{}" y="{}" width="{}" height="{}"{} {}/>"#,
                n(rect.min.x),
                n(rect.min.y),
                n(rect.width()),
                n(rect.height()),
                if rx > 0.0 { format!(r#" rx="{}""#, n(rx)) } else { String::new() },
                paint(r.fill.a() > 0, w)
            ));
        }
        Shape::CubicBezier(b) => {
            let [a, c1, c2, e] = b.points;
            body.push_str(&format!(
                r#"<path d="M{} {}C{} {} {} {} {} {}{}" {}/>"#,
                n(a.x),
                n(a.y),
                n(c1.x),
                n(c1.y),
                n(c2.x),
                n(c2.y),
                n(e.x),
                n(e.y),
                if b.closed { "Z" } else { "" },
                paint(b.closed && b.fill.a() > 0, path_width(&b.stroke))
            ));
        }
        Shape::Noop => {}
        other => panic!("{i:?}: no SVG for {other:?}"),
    };
    fn each(s: &Shape, f: &mut dyn FnMut(&Shape)) {
        match s {
            Shape::Vec(v) => v.iter().for_each(|s| each(s, f)),
            s => f(s),
        }
    }
    for c in &out.shapes {
        each(&c.shape, &mut |s| add(s, &mut body));
    }
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {s} {s}" stroke-linecap="round" stroke-linejoin="round">{body}</svg>"#,
        s = n(ICON_SIDE)
    )
}

/// One stitch type: what the glossary says about it.
pub struct StitchEntry {
    pub kind: Kind,
    /// As Stitch › Stitch Type names it.
    pub name: &'static str,
    /// Its key there ("" for none).
    pub key: &'static str,
    /// What it sews, in a sentence.
    pub summary: &'static str,
    /// What it's good for.
    pub use_for: &'static str,
}

/// Stitch › Stitch Type, in its order.
pub const STITCHES: [Kind; 13] = [
    Kind::Fill,
    Kind::Satin,
    Kind::Run,
    Kind::Contour,
    Kind::Blanket,
    Kind::Applique,
    Kind::Meander,
    Kind::Cross,
    Kind::Tartan,
    Kind::Motif,
    Kind::Couching,
    Kind::Manual,
    Kind::Skip,
];

pub fn stitch(k: Kind) -> StitchEntry {
    let (name, key, summary, use_for) = match k {
        Kind::Fill => (
            "Fill",
            "F",
            "Rows of stitches, back and forth, covering the whole shape.",
            "Large areas. Set the rows' direction with the Fill Angle tool.",
        ),
        Kind::Satin => (
            "Satin",
            "S",
            "Long, smooth stitches from one side of a shape to the other.",
            "Borders, lettering and narrow shapes, up to about 10 mm wide: they shine.",
        ),
        Kind::Run => (
            "Run",
            "R",
            "A single line of stitches along the outline.",
            "Outlines, fine details and lines. Choose Triple for a bolder line.",
        ),
        Kind::Contour | Kind::Ripple => (
            "Contour Fill",
            "C",
            "Rows that follow the outline in or go round in circles, as rings or a spiral.",
            "Round shapes, and fills that should follow their shape. Raise Spacing for light, open rows.",
        ),
        Kind::Blanket => (
            "Blanket",
            "",
            "A line with prongs into the shape, like a blanket's edge.",
            "Edging appliqué, and a hand-sewn look.",
        ),
        Kind::Couching => (
            "Couching",
            "",
            "Yarn laid along the line and held down by small triangles, each pointing the way it's sewn. The machine stops before each line.",
            "Bold lines and letters in yarn, on machines with a couching foot \"Y\" (Brother Stellaire, Luminaire).",
        ),
        Kind::Applique => (
            "Appliqué",
            "",
            "Sews a placement line, stops for you to lay fabric, tacks it down, stops for you to trim it, then covers the edge in satin.",
            "Big areas in fabric instead of thread: quicker to sew, and softer.",
        ),
        Kind::Meander => (
            "Meander Fill",
            "",
            "One wandering line through the shape, like quilting.",
            "A light, textured fill that lets the fabric show.",
        ),
        Kind::Cross => (
            "Cross-Stitch",
            "",
            "A grid of little X's.",
            "The look of hand cross-stitch.",
        ),
        Kind::Tartan => (
            "Tartan",
            "",
            "Woven stripes in several threads.",
            "Plaid and tartan patterns.",
        ),
        Kind::Motif => (
            "Pattern Fill",
            "",
            "Texture marks a solid fill. Motif repeats the drawing in running stitches.",
            "Choose a swatch or use **Object › Create Pattern…** to save your own drawing.",
        ),
        Kind::Photo => (
            "Photo",
            "",
            "A picture sewn by its light and dark, in one thread: rows that are wide where it's dark and a single line where it's light.",
            "Portraits and pets, from **File › Trace Image**. Resize it or change a setting and it's sewn again.",
        ),
        Kind::Manual => (
            "Manual Stitches",
            "",
            "Every point of the path is where the needle goes in.",
            "Stitches from a machine file you opened, and digitizing stitch by stitch.",
        ),
        Kind::Skip => (
            "Don't Stitch",
            "X",
            "The object stays in your design but isn't sewn.",
            "Guides, and parts you want to keep but not sew.",
        ),
    };
    StitchEntry {
        kind: k,
        name,
        key,
        summary,
        use_for,
    }
}

/// The thread the stitch types' samples are sewn in.
const SAMPLE_THREAD: &str = "#2f6f8f";

/// The shape each stitch type's sample is sewn from, as an SVG in mm: a
/// leaf, the same for each so they compare, but for satin (a column, as
/// satin is meant for) and manual stitches (a zigzag line, every point a
/// stitch). None for Don't Stitch, which sews nothing.
pub fn sample_svg(k: Kind) -> Option<String> {
    const LEAF: &str = "M4 20 C10 6 26 2 36 4 C34 16 22 30 4 20 Z";
    let shape = match k {
        Kind::Skip => return None,
        Kind::Satin => format!(
            r#"<path d="M5 25 C10 8 26 4 35 10 L33 14 C25 9 13 12 10 27 Z" fill="{SAMPLE_THREAD}"/>"#
        ),
        Kind::Manual => {
            // A wave of short stitches, placed one by one.
            let pts: Vec<String> = (0..=48)
                .map(|i| {
                    let x = 4.0 + i as f64 * 32.0 / 48.0;
                    let y = 15.0 + 7.0 * (i as f64 * 0.4).sin();
                    format!("{x:.2} {y:.2}")
                })
                .collect();
            format!(
                r#"<path d="M{}" fill="none" stroke="{SAMPLE_THREAD}"/>"#,
                pts.join(" L")
            )
        }
        Kind::Run => format!(r#"<path d="{LEAF}" fill="none" stroke="{SAMPLE_THREAD}"/>"#),
        _ => format!(r#"<path d="{LEAF}" fill="{SAMPLE_THREAD}"/>"#),
    };
    Some(format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="40mm" height="30mm" viewBox="0 0 40 30">{shape}</svg>"#
    ))
}

/// A stitch type's sample, planned by the engine at its own settings and
/// written as a stitch plan (`formats::plan`), which the site's stitch
/// player reads.
pub fn sample_plan(k: Kind) -> Option<Vec<u8>> {
    let svg = sample_svg(k)?;
    let mut d = zigzag::document::Document::from_svg(&svg, k.name(), None).ok()?;
    for s in &mut d.shapes {
        s.params.kind = Some(k);
        // A motif fill needs a motif: a small wave, as someone might draw
        // and save with Object › Create Pattern.
        if k == Kind::Motif {
            s.params.motif = Some(vec![vec![(0.0, 1.5), (1.5, 0.0), (3.0, 1.5), (4.5, 3.0), (6.0, 1.5)]]);
            s.params.tile = Some((6.0, 4.0));
        }
    }
    let design = d.plan();
    Some(zigzag::formats::plan::write(&design, &d.settings.export_options()))
}

/// The glossary as the website reads it (`docs/glossary.json`).
pub fn json() -> serde_json::Value {
    use serde_json::json;
    let tools: Vec<_> = TOOLS
        .iter()
        .map(|&t| {
            let e = tool(t);
            json!({
                "id": format!("{t:?}").to_lowercase(),
                "name": e.name,
                "key": e.key,
                "group": e.group,
                "icon": icon_svg(icon(t)),
                "summary": e.summary,
                "how": e.how,
            })
        })
        .collect();
    let stitches: Vec<_> = STITCHES
        .iter()
        .map(|&k| {
            let e = stitch(k);
            json!({
                "id": k.name(),
                "name": e.name,
                "key": e.key,
                "summary": e.summary,
                "use_for": e.use_for,
                "sample": sample_svg(k).map(|_| format!("glossary/{}.zzplan", k.name())),
            })
        })
        .collect();
    json!({
        "version": env!("CARGO_PKG_VERSION"),
        "tools": tools,
        "stitches": stitches,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::{Action, Entry, menus};

    /// What `docs/glossary.json` should hold.
    fn written() -> String {
        serde_json::to_string_pretty(&json()).unwrap() + "\n"
    }

    #[test]
    fn glossary_json_is_up_to_date() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/glossary.json");
        if std::env::var_os("UPDATE_GLOSSARY").is_some() {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, written()).unwrap();
        }
        let on_disk = std::fs::read_to_string(&path).unwrap_or_default();
        assert!(
            on_disk == written(),
            "docs/glossary.json is out of date: run UPDATE_GLOSSARY=1 cargo test --features gui glossary"
        );
    }

    /// The stitch types' samples, in `docs/glossary/`: written with the
    /// JSON, but not compared with it, as any change to the planner
    /// would change them. Each is there and sews something.
    #[test]
    fn every_stitch_type_has_a_sample_that_sews() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/glossary");
        let update = std::env::var_os("UPDATE_GLOSSARY").is_some();
        if update {
            std::fs::create_dir_all(&dir).unwrap();
        }
        for &k in &STITCHES {
            let Some(plan) = sample_plan(k) else {
                assert_eq!(k, Kind::Skip);
                continue;
            };
            let read = zigzag::formats::plan::read(&plan).unwrap();
            let stitches: usize = read.0.blocks.iter().flat_map(|b| &b.runs).map(|r| r.pts.len()).sum();
            assert!(stitches > 20, "{k:?} sews {stitches} stitches");
            let path = dir.join(format!("{}.zzplan", k.name()));
            if update {
                std::fs::write(&path, &plan).unwrap();
                // (To look at: UPDATE_GLOSSARY_PNG=folder.)
                if let Some(png) = std::env::var_os("UPDATE_GLOSSARY_PNG") {
                    let opt = zigzag::formats::preview::PreviewOptions {
                        background: [248, 245, 238],
                        ..Default::default()
                    };
                    let img = zigzag::formats::preview::render_png(&read.0, &opt, 600).unwrap();
                    std::fs::write(std::path::Path::new(&png).join(format!("{}.png", k.name())), img).unwrap();
                }
            }
            assert!(path.exists(), "no sample for {k:?}: run UPDATE_GLOSSARY=1 cargo test --features gui glossary");
        }
    }

    #[test]
    fn every_tool_in_the_strip_is_in_the_glossary_once() {
        use crate::flyout::{
            BRUSH_GROUP, BUILD_GROUP, DIRECT_GROUP, PEN_GROUP, SAMPLE_GROUP, TYPE_GROUP,
        };
        let mut strip: Vec<Tool> = crate::commands::TOOLS.iter().map(|t| t.0).collect();
        for g in [
            &DIRECT_GROUP[..],
            &PEN_GROUP,
            &BRUSH_GROUP,
            &BUILD_GROUP,
            &SAMPLE_GROUP,
            &TYPE_GROUP,
        ] {
            strip.extend(g.iter().map(|e| e.0));
        }
        // (In the strip, but not one of `commands::TOOLS`: see `chrome`.)
        strip.push(Tool::Rotate);
        strip.push(Tool::Gradient);
        for t in strip {
            assert!(TOOLS.contains(&t), "{t:?} isn't in the glossary");
        }
        for (i, t) in TOOLS.iter().enumerate() {
            assert!(!TOOLS[i + 1..].contains(t), "{t:?} is in it twice");
        }
    }

    #[test]
    fn the_glossary_names_tools_and_keys_as_the_strip_does() {
        use crate::flyout::{
            BRUSH_GROUP, BUILD_GROUP, DIRECT_GROUP, PEN_GROUP, SAMPLE_GROUP, TYPE_GROUP,
        };
        for (t, label, key) in crate::commands::TOOLS {
            let e = tool(t);
            // (The strip's slot for the shapes is named for the one in it.)
            if t != Tool::Shape {
                assert_eq!(e.name, label, "{t:?}");
            }
            assert_eq!(e.key, key.name(), "{t:?}");
        }
        for g in [
            &DIRECT_GROUP[..],
            &PEN_GROUP,
            &BRUSH_GROUP,
            &BUILD_GROUP,
            &SAMPLE_GROUP,
            &TYPE_GROUP,
        ] {
            for (t, name, key, ic) in g {
                assert_eq!(icon(*t), *ic, "{t:?}'s icon");
                let e = tool(*t);
                assert_eq!(e.name, *name, "{t:?}");
                assert_eq!(e.key, *key, "{t:?}");
                assert!(e.group.is_some(), "{t:?} is in a group");
            }
        }
        for &t in &TOOLS {
            let e = tool(t);
            assert!(!e.summary.is_empty() && !e.how.is_empty(), "{t:?}");
        }
    }

    #[test]
    fn the_glossary_has_every_stitch_type_as_the_menu_names_it() {
        let mut menu = Vec::new();
        fn walk(es: &[Entry], out: &mut Vec<(Kind, &'static str, &'static str)>) {
            for e in es {
                match e {
                    Entry::Item(Action::Kind(k), label, sc) => {
                        out.push((*k, *label, sc.map(|s| s.key.name()).unwrap_or("")))
                    }
                    Entry::Sub(_, v) => walk(v, out),
                    _ => {}
                }
            }
        }
        for (_, es) in menus() {
            walk(&es, &mut menu);
        }
        assert_eq!(
            menu.iter().map(|m| m.0).collect::<Vec<_>>(),
            STITCHES.to_vec(),
            "Stitch › Stitch Type and the glossary list the same types, in the same order"
        );
        for (k, label, key) in menu {
            let e = stitch(k);
            assert_eq!((e.name, e.key), (label, key), "{k:?}");
        }
    }
}

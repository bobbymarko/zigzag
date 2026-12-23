//! The window, described for an agent: which tool, menu command, panel or
//! key does a thing by hand (the `gui_guide` tool). An agent that can
//! change a design can then also say how the person would do it
//! themselves, which is what someone learning ZigZag, or writing a
//! tutorial for it, asks.
//!
//! It's built from what the window is built from, so it can't fall behind
//! it: the tools from the glossary, the menus from `commands::menus`, the
//! panels from `dock::PanelId`. What's written here by hand (what each
//! panel holds, and where each of the agent's tools and each of
//! `set_object`'s settings is in the window) names what's on screen only
//! inside marks, and the tests check every one of them against the window:
//!
//! - `**Stitch › Break into Columns**`: a menu command or submenu, by its
//!   path;
//! - `**Fill Angle**`: a tool, a panel or a stitch type, by its name;
//! - `[[Lean]]`: a row, button or choice in a panel, by its label.
//!
//! The marks come off before the text is given out, and the glossary's own
//! (`{alt}`, `{cmd}`, `{Shift}`) become the keys of the system ZigZag is
//! running on. The text is English, as the agent's instructions are; where
//! the window is in another language, each tool, command and panel also
//! has its name as the person sees it (`shown_as`).

pub(crate) mod workflows;

use crate::app::{Studio, Tool};
use crate::commands::{self, Action, Entry, Sc};
use crate::shortcuts::Target;
use crate::dock::{self, PanelId};
use crate::glossary;
use serde_json::{Value, json};
use zigzag::i18n::{tr, trc};

/// How the window is laid out, for an agent that has never seen it.
const WINDOW: &str = "The menu bar is at the top. The tool strip runs down the left edge: one tool is in use at a time, each has a key, and a tool with others in its group shows them when it's pressed and held (or right-clicked). The canvas in the middle shows the hoop and the design as it will be sewn (**View › Shapes** shows the artwork instead); each open document has a tab over it. Under a selection, the contextual task bar offers the next things to do with it. The panels are on the right, each opened from the Window menu and collapsed with a click on its header. The status bar along the bottom has the design's issues at its right end: a warning sign with a count, or a check when all is well.";

/// What a panel holds, and what's done in it.
fn panel_holds(p: PanelId) -> &'static str {
    match p {
        PanelId::Objects => {
            "Every object in the design, what's sewn last (on top) at the top. Click a row to select the object, drag it to another place to change the sewing order, double-click its name (or a group's) to rename it, or press F2."
        }
        PanelId::Sequence => {
            "The design as it's sewn: a numbered bar for each color block with its thread, and the objects it sews under it. A tab beside **Layers**."
        }
        PanelId::Stitch => {
            "The selected object's stitch type, as a tile for each type, and under it that type's settings ([[Angle]], [[Spacing]], [[Length]], [[Underlay]] and so on: see the settings topic). Below those, its [[Sewing]] row: a [[Start]] menu (where its sewing starts, and a cut before it) and an [[End]] menu (where it finishes, how the thread connects to the next object and whether to stop the machine), each showing the marks of what's set."
        }
        PanelId::Transform => {
            "The selection's place and size: X and Y of a reference point, W and H, with rotate, flip, center in hoop and fit to hoop. With two or more objects selected, the Pathfinder buttons too."
        }
        PanelId::Lettering => {
            "Text's font, letter height, spacing, case, alignment, baseline (straight, an arc, or on a path) and stitch type."
        }
        PanelId::Threads => {
            "Each of the design's threads once, with how many objects use it. Click a row to select everything in that thread (in place of what was selected); click its swatch to change that thread everywhere. Not for giving one object a thread: that's the Thread Color swatch under the tools (see the color topic)."
        }
        PanelId::Document => {
            "What the design is for: its machine, [[Fabric]], [[Hoop]], [[Size]] and the color it's previewed on ([[Preview on]])."
        }
        PanelId::Agent => {
            "The agent in the app: its conversation and the prompt. It floats over the canvas's lower left."
        }
    }
}

/// Where each of the agent's tools is in the window: how the person does
/// the same by hand, or that there's nothing for them to do.
const BY_HAND: &[(&str, &str)] = &[
    ("get_design", "Nothing to do by hand: the canvas and the **Layers** panel show the design, and what's selected is lit in both."),
    ("add_svg", "**File › Import…** adds an SVG file to the open design (**File › Open…** opens it in a tab of its own). Or draw: the **Pen**, **Brush** and **Shapes** tools."),
    ("set_object", "The **Stitch** panel, with the object selected. Each setting's row is in the settings topic. One object at a time: with several selected, the panel has their settings only when they share a stitch type (a value set there then sets them all); with different types it shows a Multiple tile and no settings, until one object is selected or a tile gives them all one type."),
    ("delete_object", "Select it and press Backspace (**Edit › Delete**)."),
    ("rename_object", "Double-click its name in the **Layers** panel, press F2, or choose **Object › Rename**; Enter keeps the new name. Groups are renamed the same way."),
    ("group_objects", "Select the objects, then **Object › Group**. A click then takes the whole group; a double-click goes inside it."),
    ("ungroup_objects", "**Object › Ungroup**."),
    ("align_objects", "There's no align command by hand yet. **View › Smart Guides** snaps an object into line with the others as it's dragged, and **Object › Center in Hoop** centers the selection."),
    ("combine_shapes", "**Object › Pathfinder**, with two or more objects selected. Its buttons are in the **Transform** panel too."),
    ("move_object", "Drag its row to another place in the **Layers** panel, or use **Stitch › Sewing Order**."),
    ("transform_objects", "With **Select**: drag the object to move it, a handle of its box to resize it, just outside a corner to turn it. Or type its place and size in the **Transform** panel. **Object › Rotate…**, **Object › Flip Horizontal**, **Object › Flip Vertical** and **Object › Fit to Hoop** are in the menu."),
    ("duplicate_objects", "**Edit › Duplicate**, or {alt}-drag the object for a copy. For a copy exactly over or under its original: **Edit › Copy**, then **Edit › Paste in Front** or **Edit › Paste in Back**."),
    ("add_text", "The **Type** tool: click on the canvas and type. (**Type › Add Text…** asks for the words in a window instead.)"),
    ("edit_text", "Click the text with the **Type** tool to change its letters. Its font, height, spacing, case and baseline are in the **Lettering** panel."),
    ("list_fonts", "The font menu at the top of the **Lettering** panel."),
    ("open_file", "**File › Open…**, or drop the file on the window. A machine file opens as manual stitches; an image opens the Trace Image window."),
    ("list_documents", "The tabs over the canvas, one for each open document."),
    ("switch_document", "Click the document's tab over the canvas, or **Window › Next Document**."),
    ("new_document", "**File › New**."),
    ("group_colors", "**Stitch › Sewing Order › Group Colors**."),
    ("set_document", "The **Document** panel: the machine, [[Fabric]], [[Hoop]], [[Size]] and [[Preview on]]."),
    ("list_machines", "The machine menu in the **Document** panel, by brand and model."),
    ("render_preview", "Nothing to do by hand: the canvas already shows the stitches as they'll be sewn. **View › Shapes** shows the artwork instead, **View › Jump Stitches** the jumps, **View › Needle Points** each needle point, and **View › Play Stitch-Out** sews the design on screen (1× is the machine's own Speed, in Settings › Machines). Stitches still to come appear faded. Press Escape to see the whole design again. The status bar's arrows beside the stitch-out bar step it a stitch at a time (held, they keep stepping; Shift: ten), as do the Left and Right arrow keys on the canvas when nothing is selected."),
    ("get_annotations", "The numbered notes on the canvas. The person pins one with the speech-bubble button by the agent's prompt, or the N key, then clicks a spot or drags a box."),
    ("resolve_note", "A note's own buttons, beside it on the canvas."),
    ("make_editable", "Open the stitch file, then the Make Editable button on the strip over the canvas."),
    ("compare_original", "While a stitch file that was made editable is under review: Side by Side and Differences, in the bar at the foot of the canvas."),
    ("set_part", "While a stitch file that was made editable is under review: click a part's marker on the canvas and choose how it's read, or Looks Right."),
    ("start_variants", "The agent's own: there's nothing for the person to do until the versions are shown."),
    ("save_variant", "The agent's own."),
    ("show_comparison", "The agent's own: the versions are shown side by side with the original, and the person picks one with a click."),
    ("review_design", "The agent's own look over the design. By hand the nearest are **Window › Issues** for what's wrong and **View › Density Map** for where stitches pile up."),
    ("offer_choices", "The agent's own: a card of choices in the **Agent** panel that the person answers with a click."),
    ("ask_teach_or_do", "The agent's own: a card in the **Agent** panel asking whether to show how a thing is done or to do it, answered with a click on Teach me or Do it. The mortarboard switch at the foot of the panel has every request shown."),
    ("check_design", "**Window › Issues**, or a click on the warning sign at the right end of the status bar: the design's problems, each linked to its object."),
    ("get_cuts", "With an object selected, the connection the thread arrives by is drawn in green on the canvas; where the thread is cut before it instead, there's a red mark and no connection to take hold of. **View › Jump Stitches** shows where the thread travels, and the **Sequence** panel the color blocks in the order they're sewn. To save a cut by hand, give the thread a way to be sewn there out of sight: draw it with the **Pen** (a line from where the thread leaves to where the next object starts, under what's sewn later or along an edge in a like color), select that line and the object together, and choose **Stitch › Thread Route › Route Thread Along Path**. A cut between the parts of one object has no route to give: those are saved for the whole design by Connect and Blend in **Stitch › Simplify Design…**, or by Sew over fill in the **Document** panel's Travel row, and each leaves thread that shows."),
    ("get_svg", "Nothing to do by hand: **File › Save** writes the design as an SVG file."),
    ("select", "Click the object with **Select**, or its row in the **Layers** panel; {Shift}-click adds another or takes one away. **Edit › Select All**, **Edit › Deselect All** and **Edit › Select Same Stitch Type** are in the menu."),
    ("undo", "**Edit › Undo**."),
    ("redo", "**Edit › Redo**."),
    ("save", "**File › Save**, or **File › Save As…** for a new file."),
    ("export", "**File › Export**, then the machine's format, or **File › Export › Export All Formats…** for every one at once in a folder or .zip. **File › Print › Worksheet…** prints the worksheet. **File › Print › Template…** saves a PDF sheet at actual size, with the design (in color or black and white), its outline and center cross, to place the hoop by."),
    ("export_names", "**File › Export Names…**: paste the names (or open a CSV), choose the text, the format and a folder, and Export."),
    ("export_sizes", "**File › Export Sizes…**: tick the hoops, choose the format, and save the .zip."),
    ("place_file", "**File › Import…** (Illustrator's Place)"),
    ("reference_shapes", "**File › Import Reference Image…** puts a picture under the canvas, faded and locked, to draw over by hand: a part at a time, back to front, with the **Shapes** tool (its ellipse or rectangle) or point by point with **Curvature** (Alt-click for a corner), each part's thread picked as it's drawn."),
    ("make_picture", "There's no command for it: a picture to draw over comes from anywhere (a drawing, a photo, one made elsewhere), and **File › Import Reference Image…** puts it under the canvas."),
    ("trace_image", "Open, drop or place an image (**File › Open…**, **File › Import…**): the Trace Image window traces it into shapes, with the number of colors, the detail and the thread chart to choose there."),
    ("add_outline", "**Object › Path › Add Outline**; **Object › Path › Remove Outline** takes it off."),
    ("break_into_columns", "**Stitch › Break into Columns**, with the satin shape selected. Afterwards **Direct Selection** moves a rung's ends or a rail's points. A new column is drawn with the **Satin Column** tool, each pair of clicks a rung."),
    ("add_applique_around", "**Stitch › Appliqué › Add Appliqué Around**, with the design selected; how far it goes is [[Distance]], in the **Stitch** panel."),
    ("break_apart_applique", "**Stitch › Appliqué › Break Apart Appliqué**, with the appliqué selected; with several selected, **Stitch › Appliqué › Sew Appliqué Steps Together › All Fabric at Once** sews every placement line, then every tack-down, then every cover; **Stitch › Appliqué › Sew Appliqué Steps Together › One Piece at a Time** stops after each tack-down too (or, for pieces with none, after each cover but the last), for fabric laid down a piece at a time."),
    ("measure_stitching", "The agent's own count: there's no such list by hand. Zoomed in, **View › Needle Points** and **View › Density Map** show where stitches crowd."),
    ("create_outlines", "**Type › Create Outlines**."),
    ("convert_trace", "Select the trace, then the Convert to Stitches button in the Stitch panel. Edit Trace beside it, or a double-click, opens the picture again instead."),
    ("get_path", "**Direct Selection**: click the object to see its points and handles."),
    ("edit_path", "**Direct Selection** drags points, handles and segments; **Add Anchor Point** and **Delete Anchor Point** click a point in or out. A satin column's rails and rungs are moved the same way. There's no way yet to add a rung to a column that's already drawn by hand: draw it again with the **Satin Column** tool."),
    ("narrow_to_satin", "**Object › Path › Narrow to Satin Width**."),
    ("distort", "**Object › Distort & Transform**, then the effect; **Object › Distort & Transform › Remove Effect** takes it off."),
    ("get_stitches", "**Stitch › Edit Stitches**, or a double-click on the object with **Direct Selection**: its needle points are shown, the rest of the design dimmed."),
    ("edit_stitches", "**Stitch › Edit Stitches**, or a double-click on the object with **Direct Selection**: drag a needle point to move it, Delete takes the picked ones out, Esc when done. **Stitch › Discard Stitch Edits** makes its stitches afresh."),
    ("round_corners", "**Object › Path › Round Corners…**, or with **Direct Selection** drag the small circle inside a sharp corner."),
    ("simplify", "**Object › Path › Simplify…**"),
    ("clean_up", "**Object › Path › Clean Up…**"),
    ("fix_issues", "Fix All, the button at the top of the Issues list (**Window › Issues**, or the warning sign at the right of the status bar), or **Stitch › Fix Issues**."),
    ("simplify_design", "**Stitch › Simplify Design…**"),
    ("batch", "The agent's own: several changes as one step, which one **Edit › Undo** takes back."),
    ("send_to_skitch", "**File › Send to Machine…**"),
    ("send_to_machine", "**File › Send to Machine…**"),
    ("machine_status", "The window **File › Send to Machine…** opens says how the machine is doing."),
    ("teach", "The agent's own: it shows a thing done by hand, in the window. The lesson's bar over the canvas says how far in it is (2/8), its name and the step's sentence, and under them has a row of buttons: from the start again, back a step, play or pause, on a step, how fast it plays (back and on a step can be pressed while a step is being shown too: on finishes it quickly and shows the next) (the lesson plays through by itself; paused, the teacher waits after the step it's showing until Next or Play); Split on the bar puts the lesson on a copy at the left, the design staying the person's own at the right to try each step on (every lesson starts on the design itself; Split turned off again, what the teacher drew stays on the canvas unless the person has worked on their own side, which is then what's kept); Video… on the bar saves the lesson as a video (an MP4, or a GIF), in a shape chosen from the button's menu (as the window is, or for a phone: square, portrait 4:5, or vertical 9:16 for a reel or a story, each with the design, the camera and the words set out for that shape): it's made in the background, by a copy of ZigZag no one sees that plays the lesson from its start (the lesson's bar shows a progress bar, about how long is left and Cancel, and the window stays the person's meanwhile), as a short video to share, drawn in close on what's being done, each step's sentence in large heavy words over the picture, and a little faster, so the whole is about a minute; End, at the right of the bar's head, ends the lesson and puts the window back as the person had it before (their tool, their panels, the Agent panel), and so does Esc while the teacher's pointer moves, without putting anything back. Before a lesson opens it's rehearsed out of sight, on a copy of the design (the status line says Preparing the lesson… for a few seconds): the steps before one that can't be shown are shown, and that step goes back to the agent to be put right. A long lesson may come in parts, the first steps playing while the next are written: the bar's count then ends in a plus (2/3+) until the last have come."),
    ("gui_guide", "Help in the app itself: **Help › Tools Glossary** and **Help › Getting Started**; holding the pointer over a tool names it and its key."),
];

/// Where each of `set_object`'s settings is in the window.
const SETTINGS: &[(&str, &str)] = &[
    ("kind", "The stitch type tiles at the top of the **Stitch** panel, or **Stitch › Stitch Type**, where each type's key is shown."),
    ("angle", "**Stitch** panel, [[Angle]] (a fill's rows, a tartan's). Or the **Fill Angle** tool: drag across the fill. On a selected satin fill in Column mode, **Fill Angle** edits Stitch Direction and Virtual Divisions. See workflows for guided satin. Lean tilts the stitches."),
    ("direction_mm", "The **Fill Angle** tool: drag across the fill for a straight line, then drag the line's middle point to bend it, or click the line for another point. In the **Stitch** panel, the [[Row Shape]] menu at the end of the [[Angle]] row lays the line for you: [[Follow Shape]] down the middle of the shape, or [[Arc]], [[Peak]] or [[Wave]] across it ([[Flip]] turns it over). [[Straight]] takes it off."),
    ("spacing_mm", "**Stitch** panel, [[Spacing]]. On a satin, and on an appliqué's cover, the row is [[Density]]: the same setting, mm from one stitch to the next, so a smaller number is denser."),
    ("length_mm", "**Stitch** panel, [[Length]] or [[Stitch length]] in Motif mode."),
    ("pull_mm", "**Stitch** panel, [[Pull comp.]]."),
    ("width_mm", "In the **Stitch** panel, use [[Width]] for a satin stroke or border (expand [[Shape]] for a border), [[Cover]] for an appliqué or [[Prong]] for a blanket stitch."),
    ("satin_position_pct", "In the **Stitch** panel, find [[Position]] under [[Width]] for a satin stroke or border (expand [[Shape]] for a border), or under [[Cover]] for an appliqué."),
    ("satin_directions_mm", "**Stitch** panel, [[Direction]] row, with a satin on a filled shape selected: [[Add Line]], then drag the line's ends and its middle on the canvas; [[Reset]] takes them all off. Or the **Fill Angle** tool: click the satin to place a line, or drag across it."),
    ("satin_breaks_mm", "The **Fill Angle** tool, with one satin on a filled shape selected and its mode set to Virtual Divisions: drag right across the shape. [[Clear All]] in the **Stitch** panel's [[Direction]] row takes them off, with the directions."),
    ("satin_style", "**Stitch** panel, [[Stitch]] row of a satin: Satin, S-stitch or Zig-zag."),
    ("satin_threads", "**Stitch** panel, a satin's [[Threads]] row, under More: a thread for each strip across the column."),
    ("satin_brush", "**Stitch** panel, [[Brush]] row (a satin stroke or border): Round, Flat, Oval or Tapered. For new strokes, the **Brush** tool's bar."),
    ("satin_corner", "For a satin stroke or border, click … ([[Options]]) beside [[Stitch]] and choose Auto, Hand sewn, Mitred or Capped under [[Corner]]."),
    ("applique_cover", "**Stitch** panel, [[Cover stitch]] row (an appliqué): Satin, E stitch or V stitch. For E and V, [[Reach]] and [[Spacing]] are under it."),
    ("applique_tack", "**Stitch** panel, [[Tack-down]] row (an appliqué with a Satin cover): Off, Zigzag, E stitch, V stitch or Run."),
    ("applique_material", "**Stitch** panel, [[Steps]] row (an appliqué): the [[Appliqué material]] box."),
    ("applique_place_twice", "**Stitch** panel, [[Steps]] row (an appliqué): the [[Placement line twice]] box."),
    ("applique_distance_mm", "**Stitch** panel, [[Distance]] row (an appliqué put around a design)."),
    ("satin_brush_angle", "**Stitch** panel, the [[Angle]] row under [[Brush]], once Flat or Oval is chosen there: a calligraphy pen's angle. For new strokes, Angle in the **Brush** tool's bar."),
    ("split_mm", "For satin, click … ([[Options]]) in the **Stitch** panel to reach [[Auto split]]."),
    ("satin_edge_a_pct", "For satin, click … ([[Options]]) and choose [[Random]] under [[Edge]]. Set [[Vary edge A]] as a percentage of the width."),
    ("satin_edge_b_pct", "Click … ([[Options]]), choose [[Random]] under [[Edge]] and use [[Vary edge B]] for the opposite edge. Choose [[Straight]] to smooth both edges."),
    ("ripple_rows", "Select two open lines and click [[Ripple]] in **Stitch**, then set [[Rows]]. The count includes both edges."),
    ("ripple_reverse", "For a ripple between lines, use the right arrow for [[Forward]] or the left arrow for [[Reverse]] under [[Direction]] in **Stitch**."),
    ("split_randomness", "For satin, click … ([[Options]]) in the **Stitch** panel and adjust the [[Vary split]] percentage beside the [[Auto split]] length."),
    ("lean", "For satin, click … ([[Options]]) in the **Stitch** panel to reach [[Lean]]."),
    ("even", "For satin, click … ([[Options]]) in the **Stitch** panel. The [[Stitches]] row has the [[Even]] box."),
    ("rails", "Nothing to set by hand: a column drawn with the **Satin Column** tool, or made by **Stitch › Break into Columns**, has its two rails marked already."),
    ("border", "**Stitch** panel, [[Shape]] row: [[Column]] or [[Border]] (satin on a filled shape)."),
    ("cut", "For satin columns on a filled shape, expand [[Shape]] in the **Stitch** panel. Choose [[Cut]], [[Auto]] or [[Mitred]] under [[Corners]]."),
    ("mitred", "In the **Stitch** panel, expand [[Shape]] and choose [[Mitred]] under [[Corners]]."),
    ("spiral", "**Stitch** panel, [[Style]] row: [[Rings]] or [[Spiral]] (contour fills)."),
    ("contour_follow", "**Stitch** panel, [[Follow]] row: [[Shape]] or [[Circle]] (contour fills)."),
    ("contour_rows", "**Stitch** panel, [[Rows]] row: [[Even]] or [[Flexible]] (contour fills with [[Follow]] set to [[Shape]])."),
    ("contour_corners", "**Stitch** panel, [[Corners]] row: [[Round]] or [[Sharp]] (contour fills with [[Follow]] set to [[Shape]] and [[Rows]] to [[Even]])."),
    ("contour_rings", "**Stitch** panel, [[Join]] row: [[Sewn]] or [[Cut]] (contour fills with [[Style]] set to [[Rings]])."),
    ("contour_start", "**Stitch** panel, [[Start]] row: [[Center]] or [[Edge]] (contour fills with [[Style]] set to [[Spiral]])."),
    ("contour_center_mm", "**Stitch** panel, [[Center]] row: [[Custom]], then drag the marker (contour fills with [[Follow]] set to [[Circle]])."),
    ("contour_join_mm", "**Stitch** panel, [[Join at]] row: [[Custom]], then click the outline (contour fills with [[Style]] set to [[Rings]] and [[Join]] to [[Sewn]])."),
    ("underlay", "**Stitch** panel, [[Underlay]]."),
    ("fill_underlay", "**Stitch** panel, [[Underlay]], and its passes: [[Edge walk]] and [[Rows]]."),
    ("satin_underlay", "**Stitch** panel, [[Underlay]], and its passes: [[Center]], [[Contour]] and [[Zigzag]]."),
    ("underlay_spacing_mm", "Expand [[Underlay]] in the **Stitch** panel. Use [[Row gap]] for fill rows or [[Zigzag gap]] for satin zigzag underlay. Smaller gaps make denser underlay."),
    ("underlay_inset_mm", "Expand [[Underlay]] in the **Stitch** panel to reach [[Inset]] for fill underlay or a satin contour or zigzag."),
    ("underlay_length_mm", "Expand [[Underlay]] in the **Stitch** panel to adjust [[Length]] for fill underlay or satin center/contour underlay."),
    ("underlay_angle_deg", "Expand [[Underlay]] in the **Stitch** panel to set [[Angle]] for fill underlay rows relative to the top fill (90° runs across it)."),
    ("short_stitches", "For satin, click … ([[Options]]) in the **Stitch** panel. The [[Curves]] row has the [[Short stitches]] box."),
    ("repeats", "**Stitch** panel, [[Passes]] row: [[Single]], [[Double]] (out and back), or [[Triple]] (run)."),
    ("color", "To give an object a thread: select it (**Select** tool, click it) and keep it selected, then click the thread swatch under the tools in the tool strip (a lesson clicks it as \"Thread Color\"; the \"Thread color\" swatch in the bar under a selection is the same), which opens the thread picker for the selection, and click a thread there, by its name and number (Red (800)). Each object its own way: select the next one (the picker stays open) and click its thread. Not the **Threads** panel: clicking a row there selects every object already in that thread instead of the one you had, and a thread's swatch there changes that thread everywhere it's used (for recoloring the whole design, not one object). The **Eyedropper** tool takes another object's thread."),
    ("start", "**Stitch** panel, [[Sewing]] row, [[Start]] menu: [[Set Start Point]], then click on the object's outline where it should start sewing. [[Clear Start Point]] gives the choice back to the planner."),
    ("end", "**Stitch** panel, [[Sewing]] row, [[End]] menu: [[Set End Point]], then click on the object's outline where it should finish. [[Clear End Point]] gives the choice back to the planner."),
    ("start_mm", "As start: [[Set Start Point]] in the [[Start]] menu, then click the outline where it should start."),
    ("end_mm", "As end: [[Set End Point]] in the [[End]] menu, then click the outline where it should finish."),
    ("trim_before", "**Stitch** panel, [[Sewing]] row, [[Start]] menu: [[Trim Before]]."),
    ("trim", "**Stitch** panel, [[Sewing]] row, [[End]] menu: [[Trim After]]."),
    ("stop", "**Stitch** panel, [[Sewing]] row, [[End]] menu: [[Stop]]."),
    ("join", "**Stitch** panel, [[Sewing]] row, [[End]] menu: [[Jump to Next]] or [[Run to Next]]; [[Automatic]] lets the planner choose without changing the end point or stop."),
    ("route_mm", "With **Select**, click the green connection the thread arrives by, then drag one of its points, or a stretch of it for a new point (there is one only where the thread is sewn to the object in the open; where it's cut, a route is given with a drawn line). **Stitch › Thread Route › Route Thread Along Path** uses a path drawn for it, and **Stitch › Thread Route › Clear Thread Route** takes the route off."),
    ("hidden", "**Object › Hide**; **Object › Show All** brings everything back."),
    ("locked", "**Object › Lock**; **Object › Unlock All** undoes it."),
    ("motif", "Select a shape and choose **Pattern Fill** in **Stitch**. Choose a swatch, then Texture or Motif. Click the pencil beside the pattern to rename it, put it in a folder or change its drawing. Choose Edit on Canvas to use the drawing tools in a new tab. Click Save Pattern in the bar at the top of the canvas to update the pattern and go back to the design, then save the design to keep the change. Cancel leaves the pattern as it was. Save As makes the pattern tab a separate file. The gallery opens with All selected. Use the folder dropdown at the top left to filter patterns. To move a swatch, drag it over the dropdown and drop it on a folder. Drag one swatch onto another to reorder them. You can also reorder folders in the dropdown. Use + to make a pattern: Create on Canvas to draw it, or Import SVG. Choose New Folder… in the Folder menu to create a folder. For artwork on the canvas, choose **Object › Create Pattern…** to add a swatch."),
    ("tile_mm", "**Stitch** panel, [[Repeat spacing]]. Set the horizontal and vertical distances between repeats. Click the diagonal arrows ([[Fit spacing to motif]]) to make copies touch."),
    ("layout", "**Stitch** panel, [[Layout]], once the shape has a motif."),
    ("pattern_only", "**Stitch** panel, [[Pattern only]], once the shape has a pattern sewn as [[Texture]]. [[Length]] is then the longest stitch between its needle points."),
    ("cell_mm", "**Stitch** panel, [[Cell]] (cross-stitch)."),
    ("fade", "The **Gradient** tool: click a fill, which fades to bare fabric from then on, or drag across it to aim the fade. Its strength is Opacity in the thread picker, for the stop selected."),
    ("color_stops", "The **Gradient** tool: click a fill, then click its line to add a color, drag one to move it, or off the line to remove it. Double-click one for its thread, in the thread picker, whose Gradient tab has the same colors with their Position and Opacity. Dragging an end of the line turns the gradient and the rows."),
    ("texture", "**Stitch** panel, [[Fill Style]] (fill). Choose [[Tatami]], [[Natural]], [[Fur]] or [[Thread Painting]]. For interlocking colors, overlap the base and feather the upper fill."),
    ("stagger", "**Stitch** panel, [[Stagger]] (fill, click [[Show fill settings]] beside [[Fill Style]]). Number of rows before needle positions repeat."),
    ("randomness", "**Stitch** panel, [[Randomness]] (fill, click [[Show fill settings]] beside [[Fill Style]])."),
    ("feather_mm", "**Stitch** panel, [[Feather]] (fill, click [[Show fill settings]] beside [[Fill Style]]). Set how far the row ends vary from the outline."),
    ("feather_position", "**Stitch** panel, [[Position]] (fill, set [[Feather]] above zero). [[Inside]] shortens rows within the shape. [[Outside]] extends tips beyond its outline."),
    ("feather_side", "**Stitch** panel, [[Edges]] (fill, click [[Show fill settings]] beside [[Fill Style]] and set [[Feather]] above zero). Start and end follow the fill direction."),
];

/// Text with its marks taken off: the glossary's `{alt}`, `{cmd}` and
/// `{Key}` as the keys of this system, and `**…**` and `[[…]]` as the bare
/// name.
pub fn plain(text: &str) -> String {
    let mac = cfg!(target_os = "macos");
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find('{') {
        let Some(j) = rest[i..].find('}') else { break };
        out.push_str(&rest[..i]);
        out.push_str(match &rest[i + 1..i + j] {
            "alt" if mac => "Option",
            "alt" => "Alt",
            "cmd" if mac => "⌘",
            "cmd" => "Ctrl",
            key => key,
        });
        rest = &rest[i + j + 1..];
    }
    out.push_str(rest);
    out.replace("**", "").replace("[[", "").replace("]]", "")
}

/// A shortcut as the menus of this system show it.
pub(crate) fn shortcut(sc: Sc) -> String {
    let key = sc.key.symbol_or_name();
    if cfg!(target_os = "macos") {
        let (shift, cmd) = (if sc.shift { "⇧" } else { "" }, if sc.cmd { "⌘" } else { "" });
        format!("{}{shift}{cmd}{key}", if sc.alt { "⌥" } else { "" })
    } else {
        let (cmd, shift) = (if sc.cmd { "Ctrl+" } else { "" }, if sc.shift { "Shift+" } else { "" });
        format!("{cmd}{}{shift}{key}", if sc.alt { "Alt+" } else { "" })
    }
}

/// A place in the menus: a command, or a submenu.
struct MenuPath {
    /// "Object › Path › Simplify…", in English.
    path: String,
    /// The same as the person sees it, in the language in use.
    shown: String,
    sc: Option<Sc>,
    action: Option<Action>,
    submenu: bool,
}

/// Every menu command and submenu of this system, by its path.
fn menu_paths() -> Vec<MenuPath> {
    fn walk(at: &str, shown: &str, entries: &[Entry], out: &mut Vec<MenuPath>) {
        for e in entries {
            let (label, sc, sub) = match e {
                Entry::Item(a, _, _) if !commands::offered(*a) => continue,
                Entry::Item(_, label, sc) => (*label, *sc, None),
                Entry::Sub(title, v) => (*title, None, Some(v)),
                Entry::Recent => (commands::RECENT_TITLE, None, None),
                Entry::Machine => (commands::MACHINE_LABEL, commands::MACHINE_ITEM.1, None),
                Entry::Sep => continue,
            };
            let path = format!("{at} › {label}");
            let seen = format!("{shown} › {}", tr(label));
            if let Some(v) = sub {
                walk(&path, &seen, v, out);
            }
            out.push(MenuPath {
                path,
                shown: seen,
                action: match e {
                    Entry::Item(a, ..) => Some(*a),
                    Entry::Machine => Some(commands::MACHINE_ITEM.0),
                    _ => None,
                },
                sc,
                submenu: sub.is_some() || matches!(e, Entry::Recent),
            });
        }
    }
    let mut out = Vec::new();
    // (On a Mac these are in the app's own menu, not in the menus below.)
    if cfg!(target_os = "macos") {
        let app = [
            commands::ABOUT_ITEM,
            commands::UPDATES_ITEM,
            commands::SETTINGS_ITEM,
            commands::QUIT_ITEM,
        ];
        walk("ZigZag", "ZigZag", &app, &mut out);
    }
    for (title, entries) in commands::menus() {
        walk(title, tr(title), &entries, &mut out);
    }
    out
}

/// `shown_as`, where the window names something otherwise than the
/// English this guide is written in.
fn with_shown(mut v: Value, english: &str, shown: &str) -> Value {
    if shown != english {
        v["shown_as"] = json!(shown);
    }
    v
}

pub(crate) fn command_path(action: Action) -> Option<Vec<String>> {
    menu_paths().into_iter().find(|m| m.action == Some(action))
        .map(|m| m.shown.split(" › ").map(str::to_owned).collect())
}

fn tools_json(full: bool, studio: Option<&Studio>) -> Vec<Value> {
    glossary::TOOLS
        .iter()
        .map(|&t| {
            let e = glossary::tool(t);
            let mut v = json!({ "tool": e.name, "for": plain(e.summary) });
            let target = if t == Tool::Shape {
                Target::Shape(crate::shapes::ShapeKind::Rect)
            } else {
                Target::Action(Action::Tool(t))
            };
            let key = studio.map_or_else(|| e.key.to_string(), |s| s.shortcut_label(target));
            if !key.is_empty() {
                v["key"] = json!(key);
            }
            if t == Tool::Shape {
                v["shapes"] = json!(crate::shapes::KINDS.map(|shape| {
                    let mut item = with_shown(json!({"tool": shape.name()}), shape.name(), tr(shape.name()));
                    let key = studio.map_or_else(|| shape.key().to_string(), |s| s.shortcut_label(Target::Shape(shape)));
                    if !key.is_empty() { item["key"] = json!(key); }
                    item
                }));
            }
            if let Some(g) = e.group {
                v["in_group"] = json!(g);
            }
            if full {
                v["how"] = json!(e.how.iter().map(|s| plain(s)).collect::<Vec<_>>());
            }
            let label = studio.map_or_else(|| trc("tool", e.name), |s| s.strip_label(t, e.name));
            with_shown(v, e.name, label)
        })
        .collect()
}

fn stitch_types_json(studio: Option<&Studio>) -> Vec<Value> {
    glossary::STITCHES
        .iter()
        .map(|&k| {
            let e = glossary::stitch(k);
            let mut v = json!({
                "stitch_type": e.name,
                "sews": plain(e.summary),
                "use_for": plain(e.use_for),
                "set_with": format!("Stitch › Stitch Type › {}, or its tile in the Stitch panel", e.name),
            });
            if let Some(s) = studio {
                let action = Action::Kind(k);
                let default = commands::all_actions().iter().find(|(a, ..)| *a == action).and_then(|x| x.2);
                if let Some(sc) = s.shortcut_for_action(action, default) {
                    v["key"] = json!(shortcut(sc));
                }
                v["available_now"] = json!(s.action_enabled(action));
            } else if !e.key.is_empty() {
                v["key"] = json!(e.key);
            }
            with_shown(v, e.name, tr(e.name))
        })
        .collect()
}

fn menus_json(studio: Option<&Studio>) -> Vec<Value> {
    menu_paths()
        .into_iter()
        .filter(|m| !m.submenu)
        .map(|m| {
            let mut v = json!({ "command": m.path });
            let sc = if let (Some(s), Some(a)) = (studio, m.action) {
                v["enabled"] = json!(s.action_enabled(a));
                if let Some(on) = s.action_checked(a) {
                    v["on"] = json!(on);
                }
                s.shortcut_for_action(a, m.sc)
            } else { m.sc };
            if let Some(sc) = sc {
                v["key"] = json!(shortcut(sc));
            }
            with_shown(v, &m.path, &m.shown)
        })
        .collect()
}

/// The Window menu's command that shows a panel.
fn panel_command(p: PanelId) -> Option<String> {
    fn find(at: &str, entries: &[Entry], p: PanelId) -> Option<String> {
        entries.iter().find_map(|e| match e {
            Entry::Item(commands::Action::Panel(q), label, _) if *q == p => Some(format!("{at} › {label}")),
            Entry::Sub(title, v) => find(&format!("{at} › {title}"), v, p),
            _ => None,
        })
    }
    commands::menus().iter().find_map(|(title, entries)| find(title, entries, p))
}

fn panels_json() -> Vec<Value> {
    dock::ALL
        .iter()
        .filter_map(|&p| {
            // (Not on a device that has no such panel: see `commands::offered`.)
            let open = panel_command(p)?;
            let v = json!({ "panel": p.title(), "holds": plain(panel_holds(p)), "open_with": open });
            Some(with_shown(v, p.title(), tr(p.title())))
        })
        .collect()
}

fn settings_json() -> Vec<Value> {
    SETTINGS
        .iter()
        .map(|(name, text)| json!({ "setting": name, "of": "set_object", "by_hand": plain(text) }))
        .collect()
}

fn by_hand_json() -> Vec<Value> {
    BY_HAND
        .iter()
        .map(|(name, text)| json!({ "agent_tool": name, "by_hand": plain(text) }))
        .collect()
}

/// The app's own windows and dialogs: what each holds, by the names its
/// controls show, and how it's closed. (A lesson's answer lists what a
/// window it left open holds; this is for knowing before it's opened.)
const WINDOWS: &[(&str, &str)] = &[
    ("Keyboard Shortcuts", "**Edit › Keyboard Shortcuts…** lists Tools and Menu Commands. Select an entry to record a combination, check for conflicts and use Undo or Cancel to revert. The guide shows current keys. Use the menu or tool name when the shortcut is unassigned."),
    ("In any dialog", "A dialog (Settings, Simplify Design, Simplify, Rotate, Round Corners) has to be answered before anything behind it can be used: its OK or Done, or Cancel. Enter is its main button and Escape its Cancel, so a value typed into one of its fields is entered with Tab. A window that floats (Trace Image, Clean Up, Test Swatches, Add Text, Offset Path) leaves the rest usable, but covers what's under it."),
    ("Settings", "Settings… is in the ZigZag menu on a Mac and at the foot of the Edit menu elsewhere. A dialog with its parts listed at the left: Machines, General, Agent, Account. Done closes it. Machines: Your Machines, with Add Machine… (a menu of brands, then the brand's models; Custom Machine… for one of your own) and Remove Machine. The machine picked in the list shows three parts below, Machine (Name, File format, Connection), Stitches (Min stitch, Speed, Tie-ins & tie-offs) and Hoops (Sizes), each with a pencil at the right of its heading that shows while the pointer is over that part (Edit Machine, Edit Stitches, Edit Hoops): it turns the part's values into fields, and Done Editing Machine / Hoops / Stitches ends that. Min stitch: no stitch shorter than this, 0.3 mm unless the machine says otherwise (what a shop's pre-flight check passes); lower, tiny stitches one after another can break the thread, which the Tiny stitches issue says. A machine's settings apply to a document once it's the document's machine: Machine, at the top of the **Document** panel (Any machine has none of its own). General: Language, Units, Show advanced settings, Theme (Match System, Light, Dark), Interface size, Layout (Standard, Compact), Use AI features, Draw stitches on the GPU, and updates. Agent: the agent the **Agent** panel talks to (Codex, Claude Code, Antigravity), Model, Effort, chat history, and the server other agents connect to (Let agents connect, Port)."),
    ("Issues", "**Window › Issues**, or the warning sign at the right end of the status bar: a list that opens over the panels at the right, a row for each problem under its object's name; a click on a row selects that object. Its header has a Fix button when ZigZag can fix some of them by itself, with no agent: what each one's own words say to do, the same every time (a narrow fill in Satin, a speck in Run, a wide satin split, the shortest stitch back to 0.3 mm, the design centered or turned to fit the hoop), all in one undo step; the rest are left for a closer look. Ask and the agent's name, a button beside it when an agent is set up, has ZigZag fix those first and then asks the agent about what's left. It isn't a panel: it stays open, covering what's under it, until Escape or a click somewhere else. Escape also lets go of the selection, so select again after."),
    ("Simplify Design", "**Stitch › Simplify Design…**: a dialog for the whole design, shown on the canvas as it's set, with the counts Now and Simplified beside each other (threads, thread changes, trims, stitches, sewing time). Threads: how many to keep. Details: the smallest detail to keep, in mm. Connect: gaps up to this long are sewn across with running stitches instead of the thread being cut (the line under it says how many cuts that leaves; these stitches show). Blend: sews across gaps up to this long where the thread is close in color to what it crosses. Order: Sew each thread together. Unite: Off, Similar Layers, All That Touch. Reset, Cancel, OK."),
    ("Simplify", "**Object › Path › Simplify…**, with objects selected: a slider from Fewer points to More detail, Auto-Simplify, and how many points it leaves. Cancel, OK."),
    ("Rotate", "**Object › Rotate…**, with objects selected: a dialog with Angle (in degrees; a positive angle turns clockwise, as in the Transform panel), a button beside it for a quarter turn more either way (Rotate Left 90°, Rotate Right 90°), Copy (make a transformed copy) and Preview. Cancel, OK."),
    ("Add Text", "**Type › Add Text…**: a window that floats, for words typed into a field instead of on the canvas. It holds the Lettering panel's rows (Text, Font, Style, Height, Tracking, Leading, Align, Stitch). Cancel; Add to Design puts the words in the hoop."),
    ("Clean Up", "**Object › Path › Clean Up…**: Stray points, Objects smaller than (mm), Extra points, each with how many it finds. Cancel, OK."),
    ("Test Swatches", "**Stitch › Test Swatches…**, with an object selected: copies of it, each with one setting stepped, to stitch out and compare. Setting, From, To, Swatches, Columns, Labels. Cancel, Make."),
    ("Trace Image", "Opens when an image is placed (**File › Import…**): the picture beside what it traces to, with Colors, Detail, Width, Remove background, Sew thin lines as lines, and a checkbox to use the machine's thread colors. Cancel; Place puts the traced shapes in the hoop."),
    ("Edit Stitches", "**Stitch › Edit Stitches** (or a double-click on the object) isn't a window but a mode: the rest of the design dims, and a bar over the canvas has Done, the Underlay checkbox and Discard Edits. Escape lets go of the points that are picked, and pressed again leaves the mode, as Done does. With **View › Smart Guides** on, a point that's dragged snaps to the points and lines near it: turn it off first where the exact spot matters."),
    ("The view", "**View › Zoom In**, **View › Zoom Out** and **View › Zoom to Fit** work about the middle of the canvas. A pinch, or the mouse wheel, zooms about the pointer: that's how a spot is brought close. Two fingers on a trackpad, the Hand tool, or Space and a drag move the view."),
];

fn windows_json() -> Vec<Value> {
    WINDOWS.iter().map(|(name, text)| json!({ "window": name, "holds": plain(text) })).collect()
}

/// The words of some text, in lower case.
fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Every string an entry says (not the names of its fields).
fn strings<'a>(v: &'a Value, out: &mut Vec<&'a str>) {
    match v {
        Value::String(s) => out.push(s),
        Value::Array(a) => a.iter().for_each(|x| strings(x, out)),
        Value::Object(o) => o.values().for_each(|x| strings(x, out)),
        _ => {}
    }
}

const TOPICS: [&str; 8] = ["workflows", "tools", "menus", "panels", "stitch_types", "settings", "by_hand", "windows"];
// (Its `screen` topic is the window itself, read by the studio: see
// `Studio::teach_screen`.)

fn topic_json(topic: &str, studio: Option<&Studio>) -> Option<Vec<Value>> {
    Some(match topic {
        "tools" => tools_json(true, studio),
        "menus" => menus_json(studio),
        "panels" => panels_json(),
        "stitch_types" => stitch_types_json(studio),
        "settings" => settings_json(),
        "by_hand" => by_hand_json(),
        "windows" => windows_json(),
        "workflows" => workflows::workflows(),
        _ => return None,
    })
}

/// A word on the language of the names, where the window isn't in English.
fn names_note() -> Option<String> {
    let code = zigzag::i18n::language();
    (code != "en").then(|| {
        format!(
            "The window is shown in another language ({code}). This guide is in English; `shown_as` is a tool's, command's or panel's name as the person sees it, so use that when you tell them where to look."
        )
    })
}

/// The `gui_guide` tool: the window as a whole, one part of it in full
/// (`topic`), or everything that matches a word (`find`).
#[cfg(test)]
pub fn gui_guide(args: &Value) -> Result<Value, String> {
    window_guide(args, None)
}

pub fn window_guide(args: &Value, studio: Option<&Studio>) -> Result<Value, String> {
    let find = args.get("find").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
    let topic = args.get("topic").and_then(Value::as_str);
    if let Some(t) = topic
        && !TOPICS.contains(&t)
    {
        return Err(format!("no topic `{t}`: {}", TOPICS.join(", ")));
    }
    let mut out = serde_json::Map::new();
    if let Some(note) = names_note() {
        out.insert("names".into(), json!(note));
    }
    if let Some(find) = find {
        // Every word asked for has to begin a word of the entry, whatever
        // its case: "rung" finds rungs, and "lean" doesn't find Clean Up.
        let asked = words(find);
        let matches = |v: &Value| {
            let mut said = Vec::new();
            strings(v, &mut said);
            let said: Vec<String> = said.iter().flat_map(|s| words(s)).collect();
            asked.iter().all(|w| said.iter().any(|s| s.starts_with(w.as_str())))
        };
        let mut found = 0;
        // (Nothing to look for, of what was asked: a mark or two with no
        // word in it finds nothing, not all there is.)
        for t in TOPICS.iter().filter(|t| !asked.is_empty() && topic.is_none_or(|only| only == **t)) {
            let hits: Vec<Value> = topic_json(t, studio).unwrap().into_iter().filter(|v| matches(v)).collect();
            if !hits.is_empty() {
                found += hits.len();
                out.insert((*t).into(), Value::Array(hits));
            }
        }
        if found == 0 {
            out.insert(
                "found".into(),
                json!(format!(
                    "Nothing in the window is named or described with `{find}`. Try one word, or another word for it (the person's word may not be ZigZag's: \"direction\" for angle, \"rung\" for a satin's stitch lines, \"cut\" for trim), or read a topic in full: {}.",
                    TOPICS.join(", ")
                )),
            );
        }
        return Ok(Value::Object(out));
    }
    if let Some(t) = topic {
        out.insert(t.into(), Value::Array(topic_json(t, studio).unwrap()));
        return Ok(Value::Object(out));
    }
    // The window as a whole: enough to say where anything is, with the
    // steps a `find` or a `topic` away.
    out.insert("window".into(), json!(plain(WINDOW)));
    out.insert("tools".into(), Value::Array(tools_json(false, studio)));
    out.insert(
        "menus".into(),
        json!(commands::menus().iter().map(|(title, _)| *title).collect::<Vec<_>>()),
    );
    out.insert("panels".into(), Value::Array(panels_json()));
    out.insert(
        "stitch_types".into(),
        json!(
            glossary::STITCHES
                .iter()
                .map(|&k| glossary::stitch(k).name)
                .collect::<Vec<_>>()
        ),
    );
    out.insert(
        "more".into(),
        json!("`find` with a word gives everything about it: a tool's steps, a menu command's path and key, the panel row a setting is in, and what an agent tool is by hand. `topic` gives one part in full: workflows (multi-tool examples with checks), tools (with their steps), menus (every command with its key), panels, stitch_types, settings (each of set_object's settings, by hand), by_hand (each agent tool, by hand), windows (what each of the app's own windows and dialogs holds, and how it's closed: Settings, Issues, Simplify Design, Trace Image…)."),
    );
    Ok(Value::Object(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `set_object`'s arguments that say which object, not what to set.
    const NOT_SETTINGS: [&str; 2] = ["object", "objects"];

    /// The names inside a pair of marks, in order.
    fn marked<'a>(text: &'a str, open: &str, close: &str) -> Vec<&'a str> {
        let mut out = Vec::new();
        let mut rest = text;
        while let Some(i) = rest.find(open) {
            let after = &rest[i + open.len()..];
            let j = after.find(close).unwrap_or_else(|| panic!("an open {open} in: {text}"));
            out.push(&after[..j]);
            rest = &after[j + close.len()..];
        }
        out
    }

    /// Everything written here by hand.
    fn written() -> Vec<&'static str> {
        let mut all = vec![WINDOW];
        all.extend(dock::ALL.iter().map(|&p| panel_holds(p)));
        all.extend(BY_HAND.iter().map(|e| e.1));
        all.extend(SETTINGS.iter().map(|e| e.1));
        all.extend(WINDOWS.iter().map(|e| e.1));
        all
    }

    fn agent_tools() -> Vec<String> {
        crate::tools::tool_specs()
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_owned())
            .collect()
    }

    #[test]
    fn every_menu_command_named_is_in_the_menus() {
        let paths: Vec<String> = menu_paths().into_iter().map(|m| m.path).collect();
        let mut seen = 0;
        for text in written() {
            for name in marked(text, "**", "**").into_iter().filter(|n| n.contains(" › ")) {
                assert!(paths.iter().any(|p| p == name), "no menu command `{name}`, named in: {text}");
                seen += 1;
            }
        }
        assert!(seen > 40, "{seen} commands named");
    }

    #[test]
    fn every_tool_panel_and_stitch_type_named_is_one() {
        let mut names: Vec<&str> = glossary::TOOLS.iter().map(|&t| glossary::tool(t).name).collect();
        names.extend(dock::ALL.iter().map(|p| p.title()));
        names.extend(glossary::STITCHES.iter().map(|&k| glossary::stitch(k).name));
        for text in written() {
            for name in marked(text, "**", "**").into_iter().filter(|n| !n.contains(" › ")) {
                assert!(names.contains(&name), "no tool, panel or stitch type `{name}`, named in: {text}");
            }
        }
    }

    /// A panel's rows are drawn by its code, with no list of them to read:
    /// the label has at least to be one the panels' code shows.
    #[test]
    fn every_panel_row_named_is_a_label_in_the_panels() {
        let panels = include_str!("dock.rs");
        let mut seen = 0;
        for text in written() {
            for label in marked(text, "[[", "]]") {
                assert!(
                    panels.contains(&format!("\"{label}\")")),
                    "no label `{label}` in the panels, named in: {text}"
                );
                seen += 1;
            }
        }
        assert!(seen > 40, "{seen} rows named");
    }

    #[test]
    fn every_agent_tool_is_said_by_hand_once() {
        let tools = agent_tools();
        for t in &tools {
            assert_eq!(BY_HAND.iter().filter(|e| e.0 == t).count(), 1, "{t}");
        }
        for (name, _) in BY_HAND {
            assert!(tools.iter().any(|t| t == name), "{name} isn't a tool");
        }
    }

    #[test]
    fn every_setting_of_set_object_is_said_by_hand_once() {
        let specs = crate::tools::tool_specs();
        let set_object = specs.as_array().unwrap().iter().find(|t| t["name"] == "set_object").unwrap();
        let settings: Vec<&String> = set_object["inputSchema"]["properties"]
            .as_object()
            .unwrap()
            .keys()
            .filter(|k| !NOT_SETTINGS.contains(&k.as_str()) && k.as_str() != "terse")
            .collect();
        for s in &settings {
            assert_eq!(SETTINGS.iter().filter(|e| e.0 == s.as_str()).count(), 1, "{s}");
        }
        for (name, _) in SETTINGS {
            assert!(settings.iter().any(|s| s.as_str() == *name), "{name} isn't a setting");
        }
    }

    #[test]
    fn every_panel_is_described_with_the_command_that_opens_it() {
        let paths: Vec<String> = menu_paths().into_iter().map(|m| m.path).collect();
        let panels = panels_json();
        assert_eq!(
            panels.len(),
            dock::ALL.iter().filter(|&&p| commands::offered(commands::Action::Panel(p))).count()
        );
        for p in panels {
            let open = p["open_with"].as_str().unwrap();
            assert!(paths.iter().any(|m| m == open), "{open}");
            assert!(p["holds"].as_str().unwrap().len() > 20);
        }
    }

    #[test]
    fn marks_come_off_and_keys_are_this_systems() {
        let said = plain("{alt}-drag, {cmd}-click or {Shift}-click **Object › Group** in [[Angle]]");
        let (alt, cmd) = if cfg!(target_os = "macos") { ("Option", "⌘") } else { ("Alt", "Ctrl") };
        assert_eq!(said, format!("{alt}-drag, {cmd}-click or Shift-click Object › Group in Angle"));
        let mut all: Vec<Value> = TOPICS.iter().map(|t| Value::Array(topic_json(t, None).unwrap())).collect();
        all.push(gui_guide(&json!({})).unwrap());
        let mut said = Vec::new();
        all.iter().for_each(|v| strings(v, &mut said));
        assert!(said.len() > 300, "{} strings", said.len());
        for text in said {
            assert!(!text.contains("**") && !text.contains("[[") && !text.contains('{'), "{text}");
            assert!(!text.contains("…."), "a stop after an ellipsis: {text}");
        }
    }

    /// The questions that were asked of an agent that couldn't answer them.
    #[test]
    fn marks_with_no_word_in_them_find_nothing_rather_than_everything() {
        for find in ["…", "›", "?", "--"] {
            let said = gui_guide(&json!({ "find": find })).unwrap();
            assert!(said["found"].is_string(), "{find}: {said}");
            assert!(TOPICS.iter().all(|t| said.get(*t).is_none()), "{find}");
        }
    }

    #[test]
    fn a_word_finds_where_it_is_in_the_window() {
        let rung = gui_guide(&json!({ "find": "rung" })).unwrap();
        let tools: Vec<&str> = rung["tools"].as_array().unwrap().iter().map(|t| t["tool"].as_str().unwrap()).collect();
        assert!(tools.contains(&"Satin Column"), "{tools:?}");
        let column = rung["tools"].as_array().unwrap().iter().find(|t| t["tool"] == "Satin Column").unwrap();
        assert_eq!(column["key"], "Shift+P");
        assert!(column["how"].as_array().unwrap().len() > 2, "its steps");
        assert!(
            rung["by_hand"].as_array().unwrap().iter().any(|t| t["agent_tool"] == "break_into_columns"),
            "{rung}"
        );

        let angle = gui_guide(&json!({ "find": "fill angle" })).unwrap();
        let tool = angle["tools"].as_array().unwrap().iter().find(|t| t["tool"] == "Fill Angle").unwrap();
        assert_eq!(tool["key"], "G");
        let setting = angle["settings"].as_array().unwrap().iter().find(|s| s["setting"] == "angle").unwrap();
        assert!(setting["by_hand"].as_str().unwrap().contains("Stitch Direction and Virtual Divisions"), "{setting}");

        let columns = gui_guide(&json!({ "find": "Break into Columns", "topic": "menus" })).unwrap();
        assert_eq!(columns["menus"][0]["command"], "Stitch › Break into Columns");
        assert!(columns.get("tools").is_none(), "only the topic asked for");

        let group = gui_guide(&json!({ "find": "object › group", "topic": "menus" })).unwrap();
        let key = if cfg!(target_os = "macos") { "⌘G" } else { "Ctrl+G" };
        assert_eq!(group["menus"][0]["key"], key);

        // A word is looked for as a word: not "lean" in Clean Up.
        let lean = gui_guide(&json!({ "find": "lean" })).unwrap();
        assert!(lean["settings"].as_array().unwrap().iter().any(|s| s["setting"] == "lean"));
        assert!(lean.get("menus").is_none(), "{lean}");
        // (Trim Before and Trim After, in any case.)
        assert!(gui_guide(&json!({ "find": "TRIM" })).unwrap()["settings"].as_array().unwrap().len() >= 2);

        let none = gui_guide(&json!({ "find": "zzzz" })).unwrap();
        assert!(none["found"].as_str().unwrap().contains("zzzz"));
        assert!(gui_guide(&json!({ "topic": "curtains" })).is_err());
        // What a dialog holds is found by a word, before it's opened.
        let v = gui_guide(&json!({ "find": "min stitch" })).unwrap();
        let hit = v["windows"][0].clone();
        assert_eq!(hit["window"], "Settings");
        assert!(hit["holds"].as_str().unwrap().contains("Edit Stitches"), "{hit}");
        assert!(gui_guide(&json!({ "topic": "windows" })).unwrap()["windows"].as_array().unwrap().len() > 6);
    }

    #[test]
    fn with_nothing_asked_it_is_the_window_as_a_whole() {
        let g = gui_guide(&json!({})).unwrap();
        assert_eq!(g["tools"].as_array().unwrap().len(), glossary::TOOLS.len());
        assert!(g["tools"][0].get("how").is_none(), "the steps are a find away");
        assert_eq!(g["menus"][0], "File");
        assert!(g["window"].as_str().unwrap().contains("tool strip"));
        assert!(g.get("names").is_none(), "in English, nothing to say about names");
        // Short enough to read whole: the steps and the commands aren't in it.
        assert!(g.to_string().len() < 8000, "{} characters", g.to_string().len());
    }

    #[test]
    fn in_another_language_names_are_also_as_the_person_sees_them() {
        zigzag::i18n::set_thread_language(Some("de"));
        let g = gui_guide(&json!({ "topic": "menus" })).unwrap();
        zigzag::i18n::set_thread_language(None);
        assert!(g["names"].as_str().unwrap().contains("de"));
        let undo = g["menus"].as_array().unwrap().iter().find(|m| m["command"] == "Edit › Undo").unwrap();
        let shown = undo["shown_as"].as_str().expect("its German name");
        assert_ne!(shown, "Edit › Undo");
    }
}

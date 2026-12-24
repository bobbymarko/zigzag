//! Multi-tool lessons. These examples are also played by the Studio tests.
//! Use the real selection and palette when adapting the examples.
use super::*;
use crate::tool_options::Item;

pub(super) fn workflows() -> Vec<Value> {
    vec![
        json!({
            "workflow":"Guided satin path, stitch direction and virtual divisions",
            "requires":"One visible filled outline set to Satin, in Column mode. Borders, strokes and live text do not accept these guides. Use the Fill Angle tool. Its top bar changes for a satin selection.",
            "how":"In Virtual Divisions, drag an automatic purple join by its end or middle to adjust it. Double-click inside the satin or drag edge to edge to add a division. ZigZag uses existing stitches to suggest a direction on each side. Switch to Stitch Direction and adjust the yellow lines or add any missing ones. Select a magenta division to delete it. Clear All restores automatic satin.",
            "example_for":"An empty design, with a narrow 4 × 10 mm band centered in the hoop. Adapt the points using get_path. The current guide counts follow the two button labels.",
            "steps":[
                {"say":"Draw a narrow band.", "do":[{"tool":"Rectangle"},{"drag":{"from":{"mm":[-2,-5]},"to":{"mm":[2,5]}}}]},
                {"say":"Choose satin and zoom in to place guides.", "do":[{"click":{"panel":"Stitch","label":"Satin"}},{"zoom":{"mm":[0,0],"across_mm":18}},{"tool":"Fill Angle"}]},
                {"say":"Divide the band without cutting its outline.", "do":[{"click":tr("Virtual Divisions")},{"drag":{"from":{"mm":[-2,0]},"to":{"mm":[2,0]}}}]},
                {"say":"Drag the right end of the division down. Check that each side has a yellow stitch direction.", "do":[{"drag":{"from":{"mm":[2,0]},"to":{"mm":[2,1]}}},{"click":tr("Stitch Direction")}]}
            ],
            "verify":"The screen selection shows one outline with one division and two directions. Check for invalid satin guides before finishing."
        }),
        json!({
            "workflow":"Compound patch or badge with Pathfinder Unite, fill angle and outline",
            "requires":"Overlapping filled shapes. Select the exposed part of the first shape and Shift-click the second. Avoid clicking the overlap twice.",
            "example_for":"An empty design. Draft the whole drawing first. Change positions, angle and thread to fit the request.",
            "steps":[
                {"say":"Draw the badge body.", "do":[{"tool":"Rectangle"},{"drag":{"from":{"mm":[-15,-8]},"to":{"mm":[15,10]}}}]},
                {"say":"Overlap the top with an oval.", "do":[{"tool":"Ellipse"},{"drag":{"from":{"mm":[-10,-16]},"to":{"mm":[10,0]}}}]},
                {"say":"Select both shapes and unite the overlap.", "do":[{"tool":"Select"},{"click":{"mm":[0,6]}},{"click":{"mm":[0,-13]},"shift":true},{"click":{"panel":"Transform","label":"Unite"}}]},
                {"say":"Turn the fill rows to thirty degrees.", "do":[{"click":{"panel":"Stitch","label":"Angle","kind":"field"}},{"type":"30"}]},
                {"say":"Add a separate outline around the finished shape.", "do":[{"menu":"Object › Path › Add Outline"}]}
            ],
            "verify":"One filled silhouette with an outline. Adjust the outline separately. Check the sewing order and preview the edges."
        }),
        json!({
            "workflow":"Two-color curved inlay with Knife and thread picker",
            "requires":"A single selected fill. Start and end the cut outside its boundary. The picker colors the selection and stays open. Escape closes it.",
            "example_for":"An empty design with Red (800) and Black (900) available. Substitute thread_picker names from screen.",
            "steps":[
                {"say":"Draw the base and choose red thread.", "do":[{"tool":"Rectangle"},{"drag":{"from":{"mm":[-20,-10]},"to":{"mm":[20,10]}}},{"click":"Thread Color"},{"click":"Red (800)"},{"key":"Escape"}]},
                {"say":"Cut a wave through the selected fill.", "do":[{"tool":"Knife"},{"drag":{"from":{"mm":[-25,0]},"via":[{"mm":[-10,6]},{"mm":[0,-6]},{"mm":[10,6]}],"to":{"mm":[25,0]}}}]},
                {"say":"Give the bottom piece a contrasting thread.", "do":[{"menu":"Edit › Deselect All"},{"tool":"Select"},{"click":{"mm":[0,8]}},{"click":"Thread Color"},{"click":"Black (900)"},{"key":"Escape"}]}
            ],
            "verify":"Two adjacent fills with different threads. Inspect the shared edge for gaps."
        }),
        json!({
            "workflow":"Curved lettering and type on a path",
            "how":"For an arc, type the words with Type, enter false, then Escape. Select the lettering and use Lettering > Baseline, Arc Over or Arc Under. For a custom curve draw a path, finish it, then click the path with Type on a Path and type. Keep text editable until font, height, spacing, alignment and baseline are correct.",
            "example_for":"An empty design. The oval becomes the baseline and stops sewing. Duplicate first if you want to keep its outline.",
            "steps":[
                {"say":"Draw an oval for the lettering to follow.", "do":[{"tool":"Ellipse"},{"drag":{"from":{"mm":[-25,-18]},"to":{"mm":[25,18]}}}]},
                {"say":"Start the text at the top of the oval.", "do":[{"tool":"Type on a Path"},{"click":{"mm":[0,-18]}}]},
                {"say":"Type the name, then press Escape to finish.", "do":[{"type":"Camp","enter":false},{"key":"Escape"}]},
                {"say":"Make the lettering uppercase while keeping it editable.", "do":[{"menu":"Type › Change Case › UPPERCASE"}]}
            ],
            "verify":"Read lettering in get_design. Check the lettering preview, tight bends and small counters. Use Select to adjust the brackets. Letters outside them will not sew. Creating outlines loses live text editing."
        }),
        json!({
            "workflow":"Reduce trims, sequence threads and route a hidden connector",
            "how":"Read get_cuts and inspect the Sequence panel. Distinguish an internal jump from a connection between objects. Select a sewn connection to bend it. A cut has no green line. For a manual route, draw a path covered by later stitching, select it and its destination, then Stitch › Thread Route › Route Thread Along Path. For internal gaps inspect Stitch › Simplify Design… and compare Connect or Blend before applying.",
            "verify":"Compare trim counts, look at Jump Stitches and use Play Stitch-Out. Avoid exposed travel, unwanted color changes and changing the layer order across overlaps."
        }),
        json!({
            "workflow":"Layered appliqué, placement, tack-down and satin cover",
            "how":"Set closed shapes to Appliqué and check Cover and Position. Break Apart Appliqué makes separately editable steps. For several pieces use Stitch › Appliqué › Sew Appliqué Steps Together. All Fabric at Once groups like steps. One Piece at a Time adds a stop after each tack-down, or after each cover but the last for pieces with none. Text works too, each letter a piece; Type › Convert to Text makes it one text again.",
            "verify":"Inspect Sequence for placement, tack-down, cover and stops in the intended order. Explain where fabric is placed or trimmed. Leave machine operation to the learner."
        }),
        json!({
            "workflow":"Shaded fill, gradient and density checks",
            "how":"Keep a solid base behind the shaded region. Select the overlay alone, choose Fill, set Angle across the transition, then click it with the Gradient tool. Preview the result before adding more layers. Compare spacing and underlay with the fabric in the Document panel.",
            "verify":"Check the area in stitches and Shapes, then Density Map and Issues. Watch for exposed fabric, stacking, and small areas that cannot carry the pattern."
        }),
        json!({
            "workflow":"Prepare a design for a machine, hoop and export",
            "how":"Check the Document panel's machine, hoop, size, fabric and units. Inspect the design bounds before fitting. Review Issues and the Sequence panel, then Play Stitch-Out. Explain the editable SVG and the machine format separately.",
            "verify":"Check the hoop, colors, stops, stitch count and remaining warnings after resizing. A system file dialog needs the person. Only save, export or send when requested."
        }),
    ]
}

/// Read the same options as the floating toolbar. An accessibility label
/// alone doesn't say which of a row of icons is active or its allowed range.
pub(crate) fn options(s: &Studio) -> Vec<Value> {
    let Some(bar) = s.tool_bar() else { return Vec::new() };
    bar.items.into_iter().filter_map(|item| Some(match item {
        Item::Words { options, chosen, .. } => json!({"choices":options, "selected":options.get(chosen)}),
        Item::Icons { options, chosen, .. } => {
            let names: Vec<_> = options.iter().map(|o| &o.name).collect();
            json!({"choices":names, "selected":names.get(chosen)})
        }
        Item::Number(n) => json!({"field":n.name.as_ref().unwrap_or(&n.label),"value":n.value,"range":n.range,"unit":format!("{:?}",n.unit)}),
        Item::Slider {label,value,range,..} => json!({"slider":label,"value":value,"range":range}),
        Item::Menu {name,label,options,..} => json!({"menu":name,"value":label,"choices":options.iter().map(|o| &o.name).collect::<Vec<_>>()}),
        Item::Kinds {kinds,chosen,..} => {
            let names: Vec<_> = kinds.into_iter().map(crate::widgets::kind_label).collect();
            json!({"choices":names,"selected":chosen.and_then(|i| names.get(i))})
        }
        Item::Action {name,..} => json!({"button":name}),
        Item::Toggle {text,on,..} => json!({"toggle":text,"on":on}),
        Item::Font {font,..} => json!({"font":font}),
        Item::Thread {name,color,..} => json!({"thread":name,"rgb":color}),
        Item::Outline {on,..} => json!({"outline":on}),
        Item::Separator => return None,
    })).collect()
}

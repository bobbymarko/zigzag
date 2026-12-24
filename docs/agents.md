# Agents (MCP)

The studio runs an MCP server on `http://127.0.0.1:7878/mcp` (Streamable HTTP,
localhost only, Origin-checked). Agents edit the live document you're looking at
(the tab in front), and every call is one undo step.

**MCP** in the status bar (bottom right, next to the Skitch) shows whether agents
can reach the studio: a gray dot while it waits, green once a client has connected,
blue and pulsing while calls come in, red if the server couldn't start. Click it for
the address, the commands to connect Claude Code and Claude Desktop (with Copy
buttons), the clients that have connected, the recent tool calls (failed ones in red,
with the error on hover) and the tools on offer.

**Claude Code:**
```sh
claude mcp add --transport http zigzag http://127.0.0.1:7878/mcp
```

**Claude Desktop / stdio clients** (`claude_desktop_config.json`):
```json
{ "mcpServers": { "zigzag": { "command": "/path/to/zigzag-mcp" } } }
```
`zigzag-mcp` forwards to the running studio. Use `--port N` if you changed it.
With `"args": ["--headless"]` it works without the app open: the same tools on a
document no one is watching (`zigzag-studio --mcp-stdio`), kept only when the
agent saves or exports it.

For a single stitch image, pass `thread_mm` (0.05 to 2.00) to `render_preview`. If omitted, it uses the Studio preview preference, initially 0.40 mm. Use 0.38 for the old MCP appearance. The override leaves the preference, artwork view and design unchanged.

Tools:
- `get_design`, `add_svg` (place/scale artwork in mm), `set_object`, `delete_object`, `move_object`, `rename_object`
- `transform_objects` (size, scale, rotate, mirror, move), `duplicate_objects`, `align_objects`, `combine_shapes` (Pathfinder)
- `add_text`, `edit_text`, `list_fonts`
- `set_document` (machine, shortest stitch, lock stitches, fabric, hoop as a standard or any `WIDTHxHEIGHT` in mm, overlaps, cap order, preview color), `list_machines`, `group_colors`
- `render_preview` (returns a PNG of the stitches), `check_design`, `get_svg`, `select`
- `review_design` (the design as an embroiderer would look it over before sewing: underlay, spacing, fill directions, empty outlines, the border, lettering size, what it costs to sew and which settings would save trims), `get_cuts` (where the thread is cut, and why), `offer_choices` (a card of choices for the person, each made with one click)
- `export` with `objects: true` also writes `FILE.objects.json`: which object each stitch, jump and trim in the machine file is for, so a checker can name the shape behind a fault
- `place_file` (a machine file into the open design at its digitized size, as one group named after the file; or an SVG or image)
- `open_file` (SVG, machine file or image, in a tab of its own), `list_documents`, `switch_document`, `new_document`, `undo`, `redo`, `save`, `export` (machine formats or `html` worksheet, or `all`: every machine format with a README, worksheet and preview into a folder or `.zip`, `extras: false` for only the machine files and README; without a format, the one the path ends in, or else the one the document's machine reads), `export_names` (one machine file per name, set in a text of the design, with a worksheet each if asked, the hoop and 5 mm letter checks as warnings; `dry_run` only checks), `export_sizes` (the design made to fill each of several hoops, stitches worked out again for each, in one `.zip`; `dry_run` only says what each size will be), `send_to_machine` (the Skitch over Bluetooth, or a Wireless LAN machine over the network, by the document's machine), `send_to_skitch`, `machine_status`
- Any tool that changes the design takes `terse: true` for a short answer (ok, the names of objects added, and the design problems that are new) instead of the whole object; on `batch` it covers every step.
- `trace_image` (PNG, JPEG, WebP, GIF, BMP or TIFF logo → shapes, colors snapped to a thread chart), `add_outline` (a satin or running-stitch outline on a filled shape, as an object of its own), `round_corners`, `simplify` (VectorCraft's 0–100 levels, or Auto), `clean_up`, `simplify_design` (fewer threads, small details and trims for the whole design; `dry_run` to see what it comes to)
- `break_into_columns` (a satin shape as the two-rail columns it's sewn as), `create_outlines` (text into shapes), `get_path` and `edit_path` (an object's points: move, add or delete a point, add or delete a subpath, which is how a column's rails and rungs are adjusted), `measure_stitching` (what shows in satin stitching, counted: stitches outside the shape, bare cloth, crowded needle points, seams, piled satin, travel in sight, trims; given an earlier result as `before` it says what moved and whether it's better, so a change can be kept or undone)
- `set_object`'s `direction_mm` (a fill's direction line: the points its rows follow, or `"follow"` for the middle of the shape), `narrow_to_satin` (a stroke wider than satin goes, drawn in to one satin stitch), `duplicate_objects` with `order` front or back (a copy exactly over or under its original), `distort` (Distort & Transform: free-distort, pucker-bloat, roughen, transform, tweak, twist, zig-zag, kept live; `none` takes it off), `get_stitches` and `edit_stitches` (an object's needle points: read them, the stitching on top or with underlay, then move, add or take out single ones, or discard the edits)
- `make_editable` (a stitch file read back as shapes), `compare_original` (how each part of it sews beside the file's own stitches: stitch type, angle, spacing, satin columns, with a picture of both) and `set_part` (a part read as satin, satin columns, fill or its original stitches, letters as editable text or as shapes, or marked as checked)
- `set_object`'s `satin_directions_mm` (the lines a satin's stitches lie along), `satin_breaks_mm` (where it breaks into columns), `satin_style` (satin, S-stitch or zigzag) and `satin_threads` (two to four threads side by side)
- `get_annotations` and `resolve_note` (the notes the person pinned on the canvas: where each is, what it says, the objects it's on; and marking one done), `start_variants`, `save_variant` and `show_comparison` (versions of the design for the person to compare side by side with the original and choose from)
- `gui_guide` (how the person does a thing by hand: the tool, menu command, panel row or key for it, and what each of these tools is in the window; `find` a word, or a `topic` in full. For an agent asked "how do I do that myself?")
- `batch`: several calls in one, all or nothing and one undo step; later steps can use earlier results (`"$0.added.0.name"`)

Arguments a tool doesn't take are refused with the ones it does (a misspelt
`widht_mm` isn't silently ignored), and each tool says whether it only reads.

Try asking: *"Draw a 50 mm round badge with mountains and a sun for my thin
cotton cap, check it, and show me the preview."*

# Stitches

## Stitch types

| Type | What it does | Works on |
|---|---|---|
| **Fill** (tatami) | Staggered rows, any angle, with underlay (edge walk + rows) and pull compensation | Filled shapes |
| **Satin** | Zigzag column between two rails, with center/contour/zigzag underlay, pull compensation and short stitches on tight curves; plain, S-stitch or zig-zag top stitching; an even zigzag (each step shared between the stitch over and the stitch back; `even=0` for one straight across and one stepping); stitches square across or leaning (`lean=8`); several threads across the column (multicolor satin) | Strokes (any width); Ink/Stitch-style two-rail paths with rungs (open rails or closed ones, a ring; the rails are the pair every rung crosses, or the ones `rails=1+2` names); **filled shapes**: rings use inner/outer outline, bars and crescents split at their tips, letters and other shapes that branch or have a counter are read as strokes by their chordal axis (the middle line of the triangulated outline: a P a stem and a bowl, a T a bar and a stem), cut into columns where the branches part, corners squared, one stroke run on and the other ended against it (the default, Corners: Cut; also what a shape that can't be read as strokes is, a square or a dot); or, with `cut=0` (Corners: Auto), read as strokes by their chordal axis, each stroke a column with its stitches square across it, corners mitred and a stroke cut off at a slant ended along the cut, unless a corner is too sharp to mitre cleanly (the point of a V) or a join can't be read clearly, when it's cut (`mitred`, Corners: Mitred, mitres every corner); or `border` follows the outline |
| **Run** | Running stitch, single, double (out and back) or triple. With an End point, it goes on over its own line to it: round a closed line by the shorter way from its Start point, or back along an open one | Strokes and outlines |
| **Ripple Between Lines** | Alternating running stitch rows between two open lines. Set the total with `ripplerows=8` (2–100), and use `ripplereverse=1` to start at the opposite end of the stitch sequence. | Two rails on one stroked path |
| **Contour** | Rows of running stitch. **Follow** is Shape (the outline, inward) or Circle (round the middle, cut off at the outline; `follow=circle`). **Style** is Rings or Spiral (`spiral`); where a shape's rows part, as in an H, each part gets its own spiral. **Rows** is Even, or Flexible for smaller and smaller copies of the outline (`rows=flexible`; a long, narrow shape keeps even rows, as copies of it would pile up along its sides). Even rows go past inner corners, like the top of a heart, round or sharp (**Corners**; `bends=round`, `bends=sharp`). **Join** says whether a stitch leads from ring to ring or each is tied off and cut (`rings=sewn`, `rings=cut`), and **Start** whether a spiral winds out from the center or in from the edge (`from=edge`). **Join at** puts the joins near a point of the outline (`joinat=0.25`, 0–1 along it), and **Center** moves what the circles go round (`middle=X:Y`); each has a marker to drag. With an End point, rings are sewn from the middle out and finish beside it; a spiral in from the edge finishes in the middle and takes no End point. **Spacing** goes from 0.25 mm, which covers the cloth, to 20 mm. A `ripple` fill in older files is an open contour | Filled shapes |
| **Blanket** | E-stitch: a line with prongs into the shape. With an End point, a closed line goes round from there and back to it, and an open one is sewn whole, then back along itself to it | Edges, appliqué |
| **Couching** | Yarn held down by small triangles, each pointing the way the line is sewn, for Brother's couching foot "Y" (Stellaire, Luminaire); the thread is cut and the machine stops before each line, so the yarn can be cut and laid at the next. With an End point, a closed line goes round from there and back to it, and an open one is sewn toward the end nearer it. A filled shape can also be filled with yarn (`border=0`): in a spiral, from the edge in or the center out, or in zigzag rows, from any corner and ending opposite it or back at the start | Strokes, outlines and filled shapes |
| **Appliqué** | Placement line → stop → tack-down → stop → cover. The cover is satin, E stitch or V stitch; the tack-down zigzag, E stitch, V stitch, a running line 1 mm inside the edge, or off (E and V covers hold the piece themselves, so they have none). Optionally a cutting guide first, sewn on the appliqué fabric with a stop to cut the piece out on it, and the placement line sewn twice. With an End point, the tack-down and the cover go round from there and back to it. Stitch › Appliqué › Add Appliqué Around puts a piece under a design, reaching 3 mm past it; **Distance** changes how far | Filled shapes |
| **Manual** | Every path point is a needle point | Imported machine files, pen tool |
| **Meander** | One wandering line through the shape, quilting style: light and soft. It begins at its Start point and finishes at its End point, going from one to the other over its own line | Filled shapes |
| **Cross-stitch** | A grid of X's, sewn as rows out and back with no stitches between the X's. With a Start or an End point, it begins or finishes there, over its own X's | Filled shapes |
| **Tartan** | Woven stripes in several threads (a mirrored sett you edit in the panel), each thread its own color block | Filled shapes |

Select a satin object. In the **Stitch** panel, open the **Stitch** menu to
choose **Satin**, **S-stitch** or **Zig-zag**. Click **…** (Options) beside it
to reveal settings shared by all three styles.
Under **Edge**, **Straight** follows the original edges. Choose **Random**
to reveal **Vary edge A** and **Vary edge B**. Both start at 15% of the satin
width. Hover over a slider to see which edge it affects. Set either side to
0% for a smooth edge, or vary it up to 40% (capped at 2 mm). Choosing
**Straight** and then **Random** restores the amounts while the document
is open. The texture repeats on export. In SVG use `edgea=20_edgeb=0` for
one textured edge.
The underlay stays on its original path. Auto Split still controls long stitches.

For a satin line or border, click **…** (Options) beside **Stitch** and
choose **Corner** above **Edge**. **Auto** fans the stitches around the bend.
**Hand sewn** extends the first column and starts the next against its
side. **Mitred** joins the columns along a diagonal. **Capped** adds a
separate cap over the turn.
In SVG, use `corner=auto`, `corner=hand`, `corner=mitre` or `corner=cap`.

Satins wider than 7 mm are **auto-split** (shorter, staggered stitches) and
use **auto spacing** (narrow columns more open, wide ones denser).

The splits are staggered from stitch to stitch. If that shows as a moiré or
as lines down a wide satin, click **…** (Options) in the Stitch panel. In
the **Auto split** row, adjust **Vary split** with the slider beside the
length. In compact mode, drag the percentage or click it to type a value.
At about 25% the splits no longer repeat. Higher values vary the stitch
lengths further. No stitch gets longer than the Auto split length, so
there can be a few more of them. The splits stay the same when you reopen
or export the design.

## Underlay

Select a fill or satin and expand **Underlay** in the **Stitch** panel.
Set **Length** from 1 to 7 mm. A fill uses 2 mm for **Edge walk** and
3 mm for **Rows** by default. With both passes on, **Auto** keeps those
separate lengths. Setting a number applies it to both passes. Double-click
the slider to restore the defaults. Satin **Center** and **Contour** use
2.5 mm by default. **Zigzag gap** controls zigzag underlay separately.

For fill rows, **Angle** runs from −90° to 90° relative to the top stitches.
At 90° the rows run across the top stitches. At 0° they follow them.
The angle follows a curved guide and reverses when you mirror the fill.
ZigZag shortens stitches around tight bends to keep the thread inside.

In SVG, `fu=walk+rows_ulen=4_ua=30` sets both passes to 4 mm and puts the
rows at 30° to the top fill. Omit `ulen` to use each pass's usual length.

## Fill styles

Select a closed shape, choose **Fill** (F), then open **Fill Style** in the
Stitch panel. In Compact layout, click **More** if the menu is hidden.
Choose a style to apply it. Each icon shows how the rows are stitched.
Use **Fill Angle** (G) to drag along the fur or bend the line to follow a curve.

| Style | Randomness | Feather depth | Edges |
|---|---:|---:|---|
| Tatami (default) | 0% | 0 mm | Neither |
| Natural | 30% | 0 mm | Neither |
| Fur | 75% | 1.5 mm | Both |
| Thread Painting | 50% | 2.5 mm | End |

All four presets use a four-row stagger. They keep the current thread,
angle, spacing, maximum stitch length and gradient. Click the arrow beside
the menu to adjust the selected style. Click it again to hide the settings
and keep your changes. The menu reads **Custom** when the values no longer
match a preset.

- **Stagger** sets how many rows pass before the needle positions repeat
  (1–8). At zero randomness, 1 aligns the rows and 4 shifts each by a
  quarter of a stitch.
- **Randomness** varies the needle positions within the rows. The pattern
  stays the same when you reopen or export the design. More variation
  can increase the stitch count.
- **Feather** varies the ends of the rows by up to 5 mm. Above zero,
  **Edges** selects the start, end or both along the fill direction.
  At 0° the start is on the left.
- **Position** sets where the tips fall relative to the outline. **Inside**
  (the default) shortens rows, with less variation on narrow shapes.
  **Outside** keeps the shape filled and extends the tips past its edge.
  The tips stop short of meeting across narrow gaps.

Underlay and automatic connecting stitches stay under the solid part of
the fill. Where a connector would show through the tips, ZigZag can trim
the thread.

A fill can change across its rows with a gradient: to bare fabric, from
one thread to another, or both. With the **Gradient** tool, click a fill.
It starts as the object's thread fading to nothing.

- Drag across the fill to aim the gradient, or drag either end of its
  line. The rows run across it, so the stitch direction turns too.
- Click the line to add a color. Drag a color to move it, or off the line
  to remove it. Colors nearer together change faster.
- Double-click a color to choose its thread. **None** makes it bare fabric.
- The thread picker has the same colors on its **Gradient** tab, where you
  can type an exact position.
- **Opacity** is how many of the rows are sewn at the selected stop. Below
  100%, what's under the fill shows through and it has no underlay.
- With every stop at 100%, the threads share the rows of one fill between
  them, so it stays solid and keeps its underlay.

In SVG use `stops=own:0+e05020:40+f0d040:100:0`: each color, where it is
and its opacity (100 if it's left out). `own` is the object's own color.
Designs saved with `fade=` sew as they did. Changing the gradient turns it
into stops.

For interlocking colors with **Inside**, overlap two shapes by at least
the feather depth. Feather the upper shape where the colors meet so the
base thread shows through. If the shapes just touch, choose **Outside**
to extend the upper thread over the other color.
Check the edge in the stitch preview and sew a small test on the same
fabric. The [four-swatch sample](../examples/fill-textures.svg) uses
Tatami and Natural across the top, Fur and Thread Painting below.

## How a design is planned

- **Remove overlaps:** fill hidden under later objects isn't sewn (keeps 0.5 mm of overlap).
- **Cap order:** center-out, bottom-up, grouped by color, still respecting layering.
- **Routing:** travel stitches stay out of sight: straight across where a straight line stays inside the fill, otherwise round the inside of its outline (Ink/Stitch's underpath), otherwise any way through the fill (round its holes, through its necks), under a satin that's about to be sewn, or under whatever is sewn later on top. An object's last piece is sewn toward the end the next object can be reached from. So satin lettering sewn stroke by stroke needs cuts only between letters when each stroke is followed by one that covers the way to it (a T's stem before its bar; an E's bars before its stem). A fill in separate parts is sewn part by part, each part's underlay and top together. So a fill with cut-outs, or a dither in scattered blocks under another color, is sewn with few or no cuts. Trims only where none of that works (up to 50 mm of travel).
- **Sewing control per object:** a start and an end point (where the thread comes in and leaves, so the next object is close), trim after, stop after (to lay foam or trim appliqué). What's left to cut is the document's Connect bar (Stitch › Simplify Design…): drag it to sew across gaps up to N mm (between objects, or the parts of one) with running stitches instead of cuts. Those stitches show, so the window counts the cuts saved as you drag and the canvas lights up what would be sewn.
- **Fabric presets:** standard, light woven, thin cotton cap, structured cap, knit, performance knit, towel and high pile, leather and vinyl.
- **Checks:** narrow fills, wide/narrow satins, small lettering, tiny gaps, fully covered objects, hoop fit.
- **Group colors:** reorder to cut thread changes without breaking layering.

# Changelog

## 0.1.29 — unreleased

- The **Curvature** tool previews the curve a click will leave: it runs
  through the snapped point under the pointer, marks that pending point
  (round for smooth, square for a corner), and shows the real curvature
  handles of the last two points and the next one — their direction lines
  and points — on the two newest stretches; they go once the point is
  placed. Pointing at the first point shows the closed shape, and going on
  from an open end previews the next point and closing too.
- The **Brush** and **Pencil** now turn a hand-drawn line, rectangle,
  triangle, diamond, regular polygon, star or ellipse into a clean shape:
  hold the pointer still at the end of the stroke, drag to resize before
  letting go, then use the selection box in Direct Selection to resize or
  rotate it. Click away to go back to the Brush or Pencil. Strokes that
  aren't close to a standard shape stay smoothed.
- **Notify When Done** in the Agent panel's ≡ menu (or **Settings › Agent**)
  tells you when an agent finishes, asks a question, runs out of time or
  stops with an error while ZigZag is in the background: with the app icon
  or a silent banner.
  It's off until you turn it on.

## 0.1.28 — 2026-12-24

Happy holidays, and thank you to everyone who contributed to this release:
Maarten Thomassen, Pedro Henrique, Steven Horner and wesleydanieell.

### Editable stitch files

- Open a stitch file (PES, DST, EXP, JEF, VP3…) and edit it like any other
  design. Choose **Make Editable**, and its stitches become fills, satins
  and lines you can reshape, resize and recolor, in the same threads and
  sewing order. Undo brings the file's own stitches back.
- Letters come back as text. ZigZag reads the words, finds the font they
  were set in among the fonts on your computer, BX fonts too, and puts real
  text in the letters' place when it sews as the file does. Type to change
  it. If no font matches, the letters stay shapes, and you can still choose
  text in the closest font. The words are read on your computer by
  StitchLetter, a small model that comes with ZigZag. Your design isn't
  sent anywhere.
- Parts that ZigZag isn't sure of are marked, and so are parts that cut the
  thread much more often than the file does, or leave gaps between columns.
  Click a marker to read that part as a fill, as satin, or as its original
  stitches. **Side by Side** and **Differences** compare the design with
  the file it came from.
- With an agent connected, the sparkle in the review bar has it go over a
  stitch file made editable. It compares each part with the file's own
  stitches, reads parts another way and puts their directions, breaks and
  settings right. You watch it work on the canvas, with what still differs
  marked and how close the design is in the bar. Stop it at any time; each
  change can be undone.
- A fill the file sews in sections, with a jump between them, comes back as
  one shape: a head sewn around an eye, say, even where the file goes
  straight on from the last of it to the body. So does one sewn in strips
  that each turn a little from the last, like foil. It gets one stitch
  direction, halfway between theirs.
- Satins come back with their stitches lying the way the file sews them,
  and broken into columns where the file breaks them.
- A file sewn finer than usual keeps its shortest stitch (0.2 mm), so the
  edges of its fills stay as smooth as they were.

### Export

- **File › Export › Export Sizes…** makes a design in several sizes at
  once. Tick the hoops, and each gets a file with the design made to fill
  it, all in one .zip with a README. Stitches are worked out again for each
  size, not stretched. The window says how big each will be and warns about
  letters too small to read. Agents have `export_sizes`, and the command
  line has `zigzag convert --sizes`.
- **Export Names…** has moved from the File menu into **File › Export**,
  beside it.
- ZigZag asks before exporting a design that's too big for your machine's
  hoops. The machine may not open the file, and doesn't always say why.
- PEN is no longer in the Export lists. It's what ZigZag sends to a Brother
  Skitch over Bluetooth, and other Brother machines can't open it. Use PES
  for those. **Send to Skitch** works as before.

### Lettering

- Satin letters are sewn as fills less often, most of all large serif and
  heavy letters that are turned. Some letters, such as a Georgia S at an
  angle, could be read as strokes one way up but not another.
- Lettering in a font with a number in its name, such as a BX font called
  "Rivermill Shelley 2 Inch", is drawn and sewn in that font instead of a
  plain default one. Designs already saved with one come back right when
  you open them. Thanks to Steven Horner.
- Add a whole folder of fonts at once. The button beside the font menu, now
  a folder with a +, offers **Add Files…**, where you can pick several, and
  **Add Folder…**, which adds every BX, TTF, OTF and TTC font in a folder
  and the folders inside it. Dropping a folder on the window does the same.
  They're copied into ZigZag's own fonts, so they keep working if the folder
  moves. The status line says how many were added and what couldn't be read.
  Text you have selected keeps its font.
- ZigZag can't open native BX fonts, only stitch-based ones. When you add a
  native one, it now says what to do instead: type your text in
  Embrilliance, export it as a PES and open that in ZigZag.
- **Font Explorer**'s button, beside the font menu, is now a row of books.
- Kerning on the second line of a text, and those after it, moves the letter
  you set it on. Before, it moved the letter after, or none at all in a BX
  font. Designs already saved open with their kerning in the right place, so
  check the spacing of any you had adjusted to make up for it. Thanks to
  Steven Horner.
- Lettering in a BX font set to **Satin** no longer takes seconds to work out
  when it's over something else. Its stitches are the font's own either way.
  Thanks to Steven Horner.

### Satin

- A satin with its **End** point partway along is sewn toward it from both
  ends, and finishes there. Before, the whole satin was sewn first, then a
  line of running stitches went over the top of it to the point. Now the
  thread gets to the far end out of sight, under stitches still to come,
  each time you move the point. Letters and other satins of several columns
  do the same, and are cut less often on the way.
- A satin line begins at its **Start** point when that's partway along, not
  at the nearest end.

### Grid

- **View › Snap to Grid** turns snapping off while the grid stays showing.
  It's in **View Options** too, and on unless you turn it off. Thanks to
  Pedro Henrique.

### Pen and Curvature

- **Settings › General › Pen and Curvature** turns snapping off for just
  those two tools: **Smart Guides**, for guides and other objects, and
  **Grid**, each by itself. Both are on unless you turn them off, and other
  tools keep their snapping. Thanks to wesleydanieell
  ([#201](https://github.com/simpsoka/zigzag/pull/201)).

### Direct Selection

- With **Direct Selection**, drag from empty canvas to select points with a
  box. Shift adds to the selection and Option (Alt) takes away, as with the
  Lasso. To pan, hold Space and drag, or use the Hand tool.
- With **Direct Selection**, hold ⌘ (Ctrl) and drag from a corner point
  to pull out both its handles, or from a point that has one to pull out the
  other. Shift keeps the handle to 45° angles. ⌘-click (Ctrl-click) a point
  to switch it between a corner and a curve. Thanks to Maarten Thomassen.

### Agent

- Agents can set which way a satin's stitches lie, where a satin breaks
  into columns, its stitch pattern (satin, S-stitch, zig-zag) and its
  threads.
- Agents are now asked to reply in plain text, so replies in the **Agent**
  panel (Gemini's most of all) aren't full of stray asterisks and other
  Markdown marks.

### ZigZag Connect

- When a stick can't be paired, ZigZag now says why: it found the stick but
  its code has run out or been used, it found the stick but couldn't
  connect to it, or it found no stick at all. Each says what to try. On a
  Mac, a link opens System Settings for the Local Network permission.
- On Linux, a stick is found with a firewall such as ufw on. If curl isn't
  installed, ZigZag says so.
- If ZigZag can't find the stick, you can enter the address on the stick's
  screen instead.
- **Send to Machine** no longer offers **Use ZigZag Connect** for a machine
  with Wi-Fi of its own. A stick you've already paired with one still
  shows, and you can pair one in **Settings › ZigZag Connect**.
- In the same window, **Instructions**, **Refresh** and **Use ZigZag
  Connect** stay in one place while ZigZag looks for your machine. They
  used to move when it wasn't found. While it searches, the button says
  **Looking…**, then **Refresh** again.

### Linux

- ZigZag updates itself when it runs from a folder you can write to, such as
  one in your home folder. **Update** in the toolbar downloads the new
  version, checks it, and **Relaunch to Update** reopens ZigZag with your
  documents as they were. Anything else you keep in the folder is left
  alone. The version before is kept for two weeks, to go back to. Thanks to
  Pedro Henrique.

### Mac App Store

- ZigZag no longer contains a private macOS call that kept it out of the
  Mac App Store. Nothing in the app used it.

### Stitch-out

- Playing or dragging through the stitch-out no longer hides the fabric,
  the grid or reference pictures around the design. Only the stitches
  still to come are faded.

### Hoops

- **View › Sewing Area** draws where your hoop lets the machine sew, in the
  hoop's own shape, and inside it the room to leave for the presser foot.
  It's off until you turn it on.
- ZigZag knows round hoops, and hoops with rounded corners. A design is
  checked against the hoop's real shape: a round badge fits a round hoop,
  and a square one that would sew past its edge is reported. Fit to Hoop,
  Fix Issues, Export and sending to a machine all go by the shape too.
- Brother PR machines have their 100, 130 and 160 mm round frames, and the
  BERNINA E 16 its 90, 120 and 150 mm round hoops.
- The Hoop menu has SewTalent and Magnetic Maggie hoops beside Mighty Hoop,
  and Mighty Hoop's 4.375″ round.
- On a Melco, Mighty Hoops have the sewing fields Melco's own software gives
  them, a few millimeters smaller. Thanks to Steven Horner.
- The Ricoma EM-1010 has the four hoops it comes with.

### Contour Fill

- **Contour Fill** has clearer choices. **Follow** the **Shape** or a
  **Circle**, each as **Rings** or a **Spiral**, so a spiral can follow the
  outline and rings can be round. **Coverage** is gone: one **Spacing** goes
  from 0.25 to 20 mm.
- Contour rows can be **Even** or **Flexible**, each a smaller copy of the
  outline. A long, narrow shape keeps even rows either way, as copies would
  pile up along its sides. **Join** says whether a stitch leads from ring
  to ring or each is tied off and cut, and **Start** whether a spiral
  begins at the center or the edge.
- A contour spiral that follows the shape no longer comes out messy in the
  middle of a star. Where a shape's rows part, as in an H, each part gets
  its own spiral with nothing sewn between them.
- Solid contours in designs you already have sew as before. Ones set to
  **Open** keep their rows and what's beneath them, with fewer stitches
  round curves, and their spirals get these fixes.
- Among the panel's advanced settings, **Corners** says whether a contour's
  rows go round inner corners, like the top of a heart, in a curve or stay
  **Sharp**. **Join at** is where its rings are joined and **Center** what
  its circles go round: set either to **Custom** and drag its marker.
- With an **End** point, a contour is sewn from the middle out and finishes
  on its outside ring, beside the point. Before, it finished in the middle
  and a line of stitches went out across the rings. A spiral that starts at
  the edge still finishes in the middle, whatever its End point.
- Agents can set `contour_follow`, `contour_rows`, `contour_rings`,
  `contour_start`, `contour_corners`, `contour_join_mm` and
  `contour_center_mm`.
- Thanks to Maarten Thomassen for the new contour choices and spirals.

### Meander and Cross-stitch

- Meander and cross-stitch fills begin at their **Start** point and finish
  at their **End** point with nothing sewn across the fill to get there.
  With both, the thread goes from one to the other over the fill's own
  lines. Before, a straight line crossed the fill to each point.

### Appliqué

- Choose the stitch that covers an appliqué's edge: **Satin**, **E stitch**
  or **V stitch**. E and V stitches hold the fabric down themselves, so
  there's no tack-down and one stop less. Set how far they reach in and how
  far apart they are.
- Under a satin cover, the **Tack-down** can be **Zigzag** as before, **E
  stitch**, **V stitch**, a **Run** just inside the edge, or **Off**.
- Two extras are off until you tick them. **Cutting guide** first sews the
  outline on the appliqué fabric by itself, with a stop before it to put
  that fabric in and one after it to cut the piece out, so the piece fits
  the placement line. **Placement line › Sew twice** sews that line there
  and back, so it's easier to see.
- The cover's width, now called **Width**, and its other settings are
  together under **Cover stitch**, at the top.
- An appliqué broken apart is easier to read in Layers and Sequence: each
  step has its own icon and says what it is, and steps in one thread are
  under one thread row.
- **Stitch › Appliqué › Add Appliqué Around** puts a piece of fabric under
  what you've selected, reaching 3 mm past it all round, and sews it just
  before the design. **Distance**, in the Stitch panel, moves its edge out
  or in, whenever you like.
- An appliqué with an **End** point has its edge sewn round from there and
  back to it. Before, the edge was sewn round from the outline's first
  point, then a line of stitches went straight across the fabric to the end
  point.
- Other appliqués in designs you already have sew as before.
- **Sew Appliqué Steps Together › One Piece at a Time** stops for each piece
  of fabric, whichever cover it has.
- The Sequence no longer says **stop** where the machine goes straight on
  from an appliqué's cover to the next object.
- Agents can set `applique_cover`, `applique_tack`, `applique_material`,
  `applique_place_twice` and `applique_distance_mm`, and put a piece under a
  design with `add_applique_around`.
- Thanks to Maarten Thomassen for the covers, tack-downs, steps and Add
  Appliqué Around.

### Run, Blanket and Couching

- A **Blanket** stitch with an **End** point stays on its own line all the
  way there. Around a closed shape it's sewn from that point and back to it.
  Along an open line it's sewn whole, then goes back over the line to the
  point. Before, a line of stitches went straight across the shape.
- A **Run** with an **End** point does the same, however many times it's sewn
  over. With a **Start** point too, a closed one goes round from there, then
  on by the shorter way to the end. Letters in a single-line font go back
  along their strokes.
- **Couching** with an **End** point no longer lays yarn straight across the
  shape to it. A closed line goes round from that point and back to it. An
  open one finishes at the end nearer the point, as going back over yarn
  catches it on the foot. A shape filled with yarn ends where its
  **Sequence** does.
- **Object › Path › Merge Run Segments** joins running stitches that touch,
  in the same thread, into one object that's sewn without a trim between
  them. Curves keep their points and handles. Where lines branch, the
  thread goes back along a line to reach the rest. Pieces with a **Stop**
  between them, or something sewn between them that they'd end up under,
  stay as they are, and ZigZag says why. Thanks to wesleydanieell
  ([#193](https://github.com/simpsoka/zigzag/pull/193)).

### Sewing order

- **Offset Path** sews its new shape just before the one it's made from,
  also after you've changed the sewing order or when they're in a group.
  It could be sewn last, over the design, or under the group's background.
- **Outline Stroke**, **Create Outlines**, **Release Compound Path** and a
  line changed to a fill keep their place in the same way.

### Offset Path and Pathfinder

- Straight sides stay straight on shapes whose corners all turn alike, such
  as a hexagon or an octagon. They bulged outward.

### Keeping your work safe

- On a Mac, **Relaunch to Update** no longer quits when ZigZag can't keep
  your unsaved changes, if the disk is full, say. It tells you and stays
  open, so you can save them first.

## 0.1.27 — 2026-12-21

### Gradients

- Fills can have a gradient: to bare fabric, through several colors, or
  both at once. Select a fill and choose the new **Gradient** tool, or
  click a fill with it: its color fades to bare fabric. Drag across the
  fill to aim it. Click its line to add a color, drag a color to change
  where it falls, or drag it off the line to remove it. Drag an end of the
  line to turn it; the stitch direction turns with it.
- The same colors are in the thread picker, on its **Gradient** tab. Pick
  a thread there for the selected color, or **None** for bare fabric. The
  threads take turns row by row, so a gradient of solid colors keeps its
  underlay. Agents can set `color_stops`.
- **Fade** has moved from the **Stitch** panel to **Gradient** in the
  thread picker, where it's a color with less **Opacity**. Fades in designs
  you already have sew the same.
- A gradient or fade turns and flips with its fill, and Paste Style copies
  it. Its stitches no longer cross narrow gaps in the shape.
- Recolor Artwork, Convert Threads, Match All to Palette and the
  **Threads** panel include every thread of a gradient, a multicolor
  satin and a tartan, not only the object's main one.

### Stitch-out

- Step through the stitch-out one stitch at a time. The **Previous
  Stitch** and **Next Stitch** arrows beside the stitch-out bar keep
  stepping while held (Shift: ten at a time). **Left** and **Right** do
  the same on the canvas when nothing is selected. The stitch just sewn
  is highlighted.
- The stitch-out plays at your machine's own speed: 1× is real time.
  Each machine has a **Speed** in **Settings › Machines** (stitches a
  minute). ZigZag's machines come with their published top speed, and
  800 is used where none is known. Playback goes from 0.1× to 64×.
- Press **Esc** during a stitch-out or while paused to see the whole
  design again. Stitches still to come appear faded, and a hint on the
  canvas shows how to leave the preview. Thanks to Maarten Thomassen.
- Choose **Stitch › Find Stitch…** or click the stitch count to jump to
  a stitch by number. A red crosshair marks the needle point, with its
  number beside it. Use the left and right arrows to follow the thread one
  stitch at a time.
- Pause over a needle point to see its position in the full stitch-out.
  The **Stitch** panel and **Issues** use the same numbering across all
  objects and colors. **Layers** still shows each object's stitch count.
- Shortening a design while its stitch-out plays ends the playback. It
  started again from the first stitch.

### Outlines, satin and fills

- Detach an outline to cut or edit it independently, or switch off just the fill.
- Choose how a satin line turns its corners: click **…** beside **Stitch**
  and set **Corner** to **Auto**, **Hand sewn**, **Mitred** or **Capped**.
  Lines with many separate outlines are sewn from each to the nearest, so
  the new corners don't add trims.
- Satin lines turn cleanly on the inside of corners at any Position,
  and small rings keep their openings.
- Choose a satin style from the **Stitch** dropdown, where an icon shows how each one sews. Click **…** (Options) beside it and choose **Straight** or **Random** under **Edge**. Random reveals a slider for each side. Hover over one to see its edge on the canvas.
- **Vary split** controls where long satin stitches split. It was called **Randomness**.
- Wide satin borders with split stitches now travel along the center
  of each side. Planning nearby ripple objects is faster, and retraced
  running stitches show the needle number for the selected pass.
- Expand **Underlay** in the **Stitch** panel to set stitch length for
  fills and satin, or change the angle of the rows under a fill. Underlay
  follows tight bends and mirrors with the fill. Thanks to Pedro Henrique
  for the controls and machine testing.
- Sew adjustable ripple rows between two lines. Import Ink/Stitch ripples
  drawn as two open rails, including their line count.
- A fill keeps following its stitch direction line however steeply the line
  bends, with its rows evenly spaced and no gaps where the line folds.
  Moving a point a little could make the stitches snap back to straight
  rows.
- A **Contour** fill of a thin or winding shape no longer takes many
  seconds to plan. As a spiral, it's sewn right across narrow parts and
  into corners, which it left bare.
- A feathered fill is feathered only at its own edge. It was also around
  shapes on top of it, where fabric showed.
- Couching is sewn as Brother sews it: from each triangle's point the
  needle goes in one straight stitch to the next triangle's point, round
  curves too, without first stitching down where the next triangle's
  base crosses the line.
- Cross-stitch sews only its X's. It no longer adds a vertical line
  between them, and takes about 40% fewer stitches.
- Choosing **Column** or **Border** for a satin no longer makes the
  **Stitch** panel jump: the **Shape** row stays under the pointer.

### Appliqué and lettering

- Long stitches in the cover of a wide appliqué are split the way a
  satin's are.
- Breaking an appliqué text apart keeps its stitches. In some fonts it
  gained or lost a few.
- **Break into Columns** keeps the holes in letters such as 6, 9, a and d
  open, and keeps a shape's outline.
- Putting text on a path keeps its name, group, place in the order and
  stitch settings. Kerning stays with its pair of letters as you type.

### ZigZag Connect

- On Mac and Linux builds from zigzag.diy, you can pair a ZigZag Connect
  stick on your network with the eight digits it shows. You can send to
  it directly, with or without an account. A new pairing links to your
  account once. Switching accounts keeps the existing link until you
  choose **Link** in **Settings › ZigZag Connect**.
- On Windows and in the Mac App Store edition, the same eight digits add
  a stick to your account. This needs stick firmware 0.2.23 or later. The
  six characters an older stick shows still work.
- You can queue several designs for an offline stick. The relay keeps
  them for up to a week. EXP designs need the stick online so ZigZag can
  send the thread colors with the design.
- Designs waiting for an offline stick avoid the names already on it. If
  the stick turns one down, ZigZag says why in **Settings › ZigZag
  Connect**, also after a restart. A server problem no longer disconnects
  your Connect account for ten minutes.

### Machines, hoops and files

- The **Machine** menu now includes BAi The Vision, The Vision 2-Head
  and The Mirror, along with the Brother Innov-is BP2100.
- Choose from 29 square and rectangular **Mighty Hoop** sizes in
  **Document › Hoop**. ZigZag saves the preset with your design.
  Entering the same dimensions by hand keeps the hoop **Custom**.
- Move and resize a sample of the planned stitches, including satin, with **File › Export › Export Test Area**.
- **File › Open Recent › Show More…** shows the designs you opened
  lately as pictures, in a new **Recent** tab of the designs window. It
  keeps your last 30; the menu still lists 10. Right-click a design to
  remove it from the list, or Clear History to empty it.
- PES and PEC files mark an appliqué's placement line and tack-down the
  way Brother does. Ordinary orange, cream and pale pink threads are no
  longer saved as appliqué steps. Thanks to Maarten Thomassen for the
  research.
- Opening a PES or PEC file with appliqué steps and saving it again keeps
  them, until you change the thread of that step.
- PES, PEC and JEF files keep a stop between two steps in the same color.
- Threads are no longer named after Brother's appliqué steps: pale pink
  was called "Applique".
- Opening a machine file and exporting it again no longer adds lock
  stitches each time.
- A design with nothing to sew isn't exported. The file it made couldn't
  be read.
- **Export Names** says which files in the folder will be replaced. Names
  in other scripts, such as Анна and 李, each have a file of their own.
- A design you moved off the middle of the hoop is there when you open it
  again. It was centered. Artwork from other programs is still centered.
- Placing a design ZigZag saved keeps its edited stitches, effects, live
  corners, satin guides, group names and text on an arc.
- You can place artwork with text on a path, and add to an SVG however its
  last tag is written.
- Names with an apostrophe no longer keep an SVG that uses single quotes
  from being edited or saved.
- An SVG with an object impossibly far away gets an error that names the
  object. It used to crash.

### Keeping your work safe

- ZigZag asks before saving over a file another app has changed since you
  opened it. **Save As** keeps both; **Replace** saves yours.
- Two tabs with the same file open no longer save over each other without
  asking.
- If ZigZag can't keep your unsaved changes when you quit, it says so and
  asks again. It also says when a design from last time can't be opened,
  and never replaces a copy it kept from an earlier crash.
- One design that can't be kept no longer stops the others from being
  kept if ZigZag quits. ZigZag names the design.
- Keys do nothing behind a question such as **Save changes?**. Ctrl+Tab
  there could switch tabs, and **Don't Save** then closed the wrong design.
  A file dropped on the window opens once you've answered.
- **Enter** presses the button that's highlighted, so on **Cancel** it
  cancels. **Tab** now shows which button that is.

### Panels, layers and issues

- With several objects selected, the **Stitch** panel's **Sewing** menus
  set **Trim Before**, the connection to the next object and **Stop** for
  all of them at once, whatever their stitch types. **Reset to Defaults**
  clears those too.
- In **Layers** and **Sequence**, **Trim After**, **Jump to Next**, **Run to
  Next** and **Stop** on one of several selected rows set all of them, as
  **Hide** and **Lock** do.
- Rename a group in Layers by double-clicking its name, pressing F2
  or choosing **Rename**. Its row stays open through Undo and Redo.
- **Issues** warns about any object that would sew nothing, whatever its
  stitch type.
- Point at the warning sign on an object in **Layers** or **Sequence** to
  see what's wrong. After **Fix All**, **Issues** says how many it fixed
  and how many need you to choose.
- **Remove Pieces** works on an object made only of pieces too short to
  trim. It did nothing before.
- **View Options** follows the View menu and includes **Density map**
  and **Sewing order**.
- A start or end point set at the far end of an open line stays there when
  you move objects or save. It jumped to the line's beginning, and the
  stitches ran back to it.
- A setting that comes from a group or a layer, such as **Trim After**,
  stays off on an object you turned it off for.
- **Backspace** removes the last point you drew with the Pen, Satin Column
  and Curvature tools after you've used the stitch-out bar. It deleted the
  selected object instead.
- When the document tabs don't all fit, scroll through them with two
  fingers or the mouse wheel.
- On Mac, a tool's pointer over the canvas is the Mac's own, so it no
  longer trails behind your hand, and the arrow no longer shows beside it.
  Over a connection line it's only the hand. The Point tool's white arrow
  is about the size of the Mac's black one.
- **Offset Path**, **Clean Up**, **Test Swatches**, **Add Text** and the
  shape size dialog work like the other dialogs. **Transform** and **Free
  Distort** open clear of what you're changing.
- Dialogs grow to fit their buttons rather than lay one over another.
  The pattern dialog's buttons overlapped in Ukrainian on Linux.
- Smaller dots and clearer lines make the Manual Stitches icon easier to
  read in the Layers panel, stitch picker and Pen tool.
- Angles, percentages and other plain numbers take a decimal comma.
- The Agent button no longer covers the thread colors in a small window,
  and menus on Mac show the "&" in their names.
- **Font Explorer** picks the font you click while its list is still
  filling in. It could pick the one above.

### Speed

- ZigZag is faster in the places you wait for it. Tracing an image, seeing
  new stitches after an edit, and saving a picture each take about a third
  of the time they did, and a design's first stitches after you open it
  about 40% less. The stitches are the same.
- Dragging or typing no longer freezes the window while a slow design is
  worked out again: the stitches follow a moment later.
- Shapes with hundreds of separate parts, such as halftone dots, and
  lettering with a distort effect are planned several times faster.
- **Sewing order** labels stay fast with hundreds of overlapping objects.
- Pictures of designs (PNG) are quicker to make. Their files are about
  50% larger.

### Agents

- **Teach me** now uses the same model and effort as the rest of the
  Agent panel. On **Default**, the agent chooses. This fixes lessons
  that could fail because ZigZag picked a model Codex couldn't use
  with your ChatGPT account. **Settings › Agent** and `/model` list
  the models reported by the installed agent.
- Undo takes back everything an agent did in one call, and a call that
  fails changes nothing. Agents are told when a value is of the wrong kind,
  and "a" and "A" are different objects to them.

### Mac App Store, Microsoft Store and Linux

- ZigZag is on its way to the Mac App Store and the Microsoft Store. New
  versions appear in each once they're approved there. The Mac App Store
  edition updates through the App Store and has no outside agents. You
  can delete your account from its **Settings**.
- The Mac App Store edition remembers files on a drive that isn't
  plugged in.
- On Linux, **Match System** follows the desktop's light or dark setting,
  and changes with it. ZigZag was always dark before.
- On Linux, **Settings › Appearance** has 12 color themes, light and dark.
  Use one all the time, or choose one for day and one for night. You can
  import and export themes as files. **Interface size** and **Layout** have
  moved there too. Thanks to Pedro Henrique.

## 0.1.26 — 2026-12-17

- On Windows, installations made with the 0.1.26 installer can download
  future updates in the background. Choose **Relaunch to Update** to
  install and reopen your designs, unsaved changes included. ZigZag
  installs a download only when its checksum and signature are right,
  and puts the version you had back if the new one doesn't start.
  Turn the checks or the downloads off in **Settings**. Portable copies
  still open GitHub.
- The **Object** menu is shorter. How things are sewn has a **Stitch**
  menu of its own: Stitch Type, Edit Stitches, Break into Columns,
  Appliqué, Sewing Order, Thread Route, Simplify Design, Fix Issues and
  Test Swatches.
- The menus have one **Rotate…**. The Rotate tool (**Shift+R**) is in the
  toolbar, and the Rotate window has 90° buttons, as the **Transform**
  panel does.
- **View** lists Shapes, Thread and Stitch Lines together, and keeps
  rulers, guides and the grid apart from what's drawn of the stitches.
  **View Options** is grouped the same way and has Guides.
- **File › Place…** is now **File › Import…**. It and Import Reference
  Image… add to the design you have open, and have their own section
  below the commands that open files.
- Rulers, guides, the grid and needle points stay as you left them when
  you open ZigZag again.
- A fill's row shapes are in a menu at the end of the **Angle** row in
  the **Stitch** panel, whose button shows the one it has. **Flip** in
  the menu turns an arc, peak or wave over. The row no longer repeats
  the **Fill Angle** tool, which is in the toolbar (**G**).
- Calligraphy lines: a **Flat** or **Oval** brush has an **Angle**, like
  an italic pen's nib. Set it in the **Brush** tool's bar before you
  paint, or in the **Stitch** panel for a satin line or border you
  already have. 0° lays the edge flat and 90° stands it upright: lines
  across the edge sew wide, lines along it narrow. The **Brush** row is
  now always in the Stitch panel for a satin line, not under More.
  Agents can set `satin_brush_angle`.
- Dropdowns look the same throughout: the stitch type and brush menus in
  the bars over the canvas, **Fill Style** and the pattern gallery match
  the rest.
- Sliders show a small line at their default once you've moved off it.
  They catch gently there as you drag, and a double-click takes them
  back. In the Stitch panel, Trace Image, the brushes, Pucker & Bloat,
  Simplify and letter tracking. Thanks to Maarten Thomassen.
- **Paint Bucket** (**Shift+K**): click inside an area that shapes or
  lines enclose, like a face inside its outline, to make a filled shape
  of it. The area under the pointer is hatched first. What lies inside
  it is left out as a hole, and the new fill is sewn over a background
  and under the outline. **Close gaps** fills across small breaks, and
  **Overlap** runs the fill under the outline. Thanks to Maarten
  Thomassen.
- Hold **Option** (**Alt** on Windows or Linux) while dragging a point to
  place it without snapping to the grid, guides or other points. Set any
  key to hold, or none, at **Ignore Snapping** under Tools in
  **Edit › Keyboard Shortcuts**. Thanks to deantonious.
- Wide satins have **Randomness** under **Auto split** (expand **Stitch**
  in the **Stitch** panel), to vary where long stitches are split when
  the regular stagger shows as a moiré. It's 0% until you set it, and no
  stitch gets longer than the Auto split length (`splitrandom=25`).
  Thanks to jcgonzato for the idea.
- Auto split no longer lines its splits up into a groove when a satin is
  a little under a whole number of split lengths wide: within half a
  millimeter for each piece, such as 13 to 14 mm split at 7 mm, or 7 to
  8 mm split at 4 mm. Those satins get one more split per stitch.
- In Trace Image, the **Edited** picture stays cropped while you drag
  **Strength** under **Remove Background**, instead of flickering.
  Thanks to SniveK.
- **Couching** fills have a **Sequence**: **Spiral**, round and round
  from the **Edge** in or the **Center** out, or **Zigzag**, rows back
  and forth from a corner, or from whichever corner lays the least yarn
  between the shape's parts (**Auto**). Zigzag rows have Fill's
  **Angle**, arrow and row shapes (**Follow Shape**, **Arc**, **Peak**,
  **Wave**), and follow a bent line as a fill's rows do.
  **End** picks where the yarn ends: **Opposite** its start, or **At
  start** (`seq=spiral|zigzag`, `from=edge|center|auto|tl|tr|bl|br`,
  `ends=opposite|start`).
- A shape that parts, like a letter M, is couched as one line of yarn:
  zigzag fills it part by part in the order that lays the least yarn
  between parts, and a spiral's rings follow each stroke, squeezed a
  little where a stroke is narrow, stepping in to the smaller parts and
  back out, with no runs across the letter. Strokes too narrow for rows
  get a line of yarn along them. Thanks to Maarten Thomassen.
- The **Shapes** view draws a couched fill filled.
- Switching between **Fill** and **Couching** gives each its own last
  spacing, instead of carrying a fill's spacing to couching or back.
- Rounded corners stay adjustable when you move, add or delete points on
  the same shape. Dragging either point of a rounded corner moves the
  corner. Bending the round itself still turns it into ordinary points.
- The **Brush** no longer hooks at the end of a line when your hand slips
  as you press or let go, so a satin line's end stays square to it.
- With the **Rotate** tool, drag the reference point to move it.
- With **Direct Selection**, clicking a point that sits on top of a
  handle picks the point.
- The **Scissors** cut a shape's outline where another line ends on it.
- Undo in the middle of a drag with the Brush, the Eraser, the Knife or
  another drawing tool drops that drag, and keeps what you can redo.
- New patterns are drawn on the canvas, with all the drawing tools.
  **Create Pattern…** opens a tab for one repeat, with **Save Pattern**
  and **Cancel** over it, and saving puts the pattern on the shape you
  had selected. The small point editor is gone: **Edit Pattern** shows
  the pattern, and **Edit on Canvas** opens it.
- A pattern's **Folder** is picked from a menu of the ones you have, with
  **New Folder…** at its end.
- **Pattern only** for a fill with a pattern's **Texture**: the needle
  goes down on the pattern, and elsewhere only where a stitch would be
  longer than **Length**, so the pattern stands out from the rows
  (`needles=pattern`). **Length** goes up to 12 mm for these fills.
  A divider sets the pattern's settings apart from the fill's.
- The pattern gallery is as tall as each folder needs, instead of staying
  short after a folder with few patterns. Thanks to Maarten Thomassen.
- The **Document** panel no longer has a line such as "no stitch under
  0.1 mm" under **Machine**. It came from the design, not the machine,
  and showed for every stitch file you opened. **Issues** still says
  when tiny stitches matter.

## 0.1.25 — 2026-12-16

- **Font Explorer** compares stitched lettering side by side. It hides
  fonts that lack characters in the preview text unless you select
  **Show incompatible fonts**. BX fonts start at their digitized height.
  The preview and **Use Font** follow your edits, with a warning when
  the scale may affect stitch quality. Drag the bar between the preview
  and the list to make either taller; double-click it to put it back.
  The list is in name order and stays put when you pick a font, and
  shows running stitch as it's sewn.
  Text in a font you don't have keeps it until you pick another.
- Changing text from a single-line font to an ordinary one sews it in
  satin again, not as a run around its letters.
- **Knife** and **Eraser** split satin columns across both rails and
  keep the rungs with their sections. **Divide** separates the remaining
  sections of a path in sewing order. Cutting preserves fine running
  stitches and their thread information.
- **VP3** import, editing, repair and export keep thread codes, shades,
  brands, names and catalog numbers. Cloud plans carry that information
  too. Opening a file keeps close trims and same-thread stops, and reads
  every design in it.
- A machine file that's damaged or cut short opens as far as it can be
  read, and ZigZag says stitches could be missing.
- **Knife** and **Eraser** leave a live trace whole. Cutting across one
  used to delete all of it. Convert it to stitches to cut it.
- The machine list is alphabetical and includes the **Brother Innov-is
  750E** with single-position hoops and PES export. Headless planning
  uses the selected machine's hoop and limits. Studio and agent previews
  share a thread width setting that leaves the stitches unchanged.
- Lettering in a single-line font can be one straight stroke: "I", "l"
  or "-" on its own is drawn and sewn like any other word.
- The **Shapes** view no longer draws long spikes out of the hair-thin
  tips a traced image can have.
- The Skitch and Send windows' menu has the same ≡ button as the panels.
- **View Options** (above the canvas) has **Rulers**, as the View menu does.
- Windows file dialogs open over Studio. Move between open menus by
  moving the pointer over their titles.
- Quit works while a dialog is open, and asks about unsaved changes.
- On Linux, text in a font you don't have is always drawn in a stand-in. It
  could be missing altogether.
- **File › Print** offers **Worksheet…** (⌘P) and **Template…**. Save
  an A4 or Letter PDF with a contour or rectangle, a cross at the
  hoop's center and rulers to check the scale. The black-and-white preview reuses its
  silhouette on repaint. PDF titles use local font outlines for scripts
  outside Latin-1. Agents can export the same template.

## 0.1.24 — 2026-12-15

A small update to 0.1.23. See [0.1.23](#0123--2026-12-15) for ZigZag
Connect, Pattern Fill, rulers and guides, and the rest of that release.

- **Trace Image** keeps the trace on screen after you crop. Zoom and
  pan the preview, or expand **Adjust image** in the right panel to change
  hue, saturation and brightness. Background settings open on their own.
- **Trace Image › Detail** now also smooths traced colour areas: below
  100, specks a pixel or two across join the colour around them.
  Reopening a 0.1.23 trace with **Edit Trace** can give slightly
  different shapes. One **Reset** at the bottom replaces the reset on
  each row.
- The Mac download is back to 83 MB, from 116 MB in 0.1.23. On a
  Mac, **Trace Image › Remove Background** uses Apple's Vision (macOS 14
  or later) and no longer offers the four downloadable models; Windows
  and Linux keep them. The `zigzag` command line no longer carries the
  model runner on any system. On macOS 11 to 13, Remove Background no
  longer finds a photo's subject.
- ZigZag speaks Ukrainian: choose **Українська** in **Settings › General
  › Language**, or in the Windows installer. Thanks to Bohdan
  ([@BogdanYaremak](https://github.com/simpsoka/zigzag/pull/120)), who
  translated and checked it by hand.
- Smart guide labels (anchor, center, path, align…) are shown in the
  window's language.
- **Issues**: ignore a single warning with **Ignore** under it. **Show
  Ignored** in the panel's menu lists ignored warnings again, each with
  **Restore**. **Hide All** is now **Ignore All**.
- **Fix All** makes each fix once per object and only makes the fix
  each issue names. It no longer grows, scales, shrinks or removes
  objects, takes out stitches or turns on Connect by itself: those stay
  choices under each issue. Satin is offered as a fix only where it
  sews well.
- **Issues › Gap under 1 mm** has a fix: **Fill Holes** fills in the
  holes and slivers too narrow to stay open, which thread would close
  up anyway, and Fix All makes it. Traced artwork, where neighbouring
  outlines overlap, often has these.
- After **Fix All**, the Issues list says how many issues it fixed and
  how many are left for you to choose a fix for.
- **Remove Pieces** works on an object that's nothing but pieces too short
  to trim. The object is no longer sewn, and its shape stays.
- Point at the warning sign on an object in **Layers** or **Sequence** to
  read what's wrong.
- An ignored warning stays ignored when its count goes from one to more
  ("1 stitch too short" to "3 stitches too short").
- **Ignore** and **Restore** wait while Fix All works, so they no longer
  undo its fixes.
- Moving a satin join now works on traced artwork with separate spots.
- Scattered spots, such as a traced highlight, are no longer mistaken
  for small lettering.
- Hoop suggestions, and the hoop a machine file opens in, measure the
  design as it's written to the machine file, so the app and the file
  checker pick the same hoop.

## 0.1.23 — 2026-12-15

### ZigZag Connect

- [ZigZag Connect](https://zigzag.diy/connect-usb/) is a Wi-Fi USB stick
  that stays plugged into your embroidery machine. Send a design from
  ZigZag and it appears in the machine's USB menu.
- Pair a stick in **Send to Machine** or **Settings › ZigZag Connect**,
  then send from Studio, Browse or Cloud. Each stick is assigned to a
  machine, and ZigZag shows **Sent** once the stick confirms the file.
- Send several designs at once. Sticks with firmware 0.2.15 or later
  receive them as a compressed batch. If a transfer stops partway,
  **Try Again** skips the files that already arrived.
- In Settings, check a stick's status, update its firmware, see recent
  transfers and manage its files. Deleting files requires firmware 0.2.16
  or later. Files that changed after you reviewed the list stay on the
  stick.
- EXP designs bring their thread colors along in an `.inf` file.

### Pattern Fill

- Choose from 48 built-in swatches in six folders. **Motif** repeats
  the drawing in running stitches. **Texture** works it into a solid fill.
- Open the gallery to see all patterns, then filter by folder. Drag a
  swatch onto the folder menu to move it. Drag swatches or folders to
  reorder them. Each design remembers its own arrangement.
- Use **+** to draw a pattern or import an SVG. To turn existing artwork
  into a swatch, select it and choose **Object › Create Pattern…**.
- Click the pencil for a quick edit or choose **Edit on Canvas** to use
  the drawing tools in a new tab. Save that tab to update the pattern
  in its original design. Save the design to keep the change.
- Set horizontal and vertical **Repeat spacing** together. The diagonal
  arrows fit the spacing to the motif. Warnings appear near the setting
  that can fix the problem.

### Drawing and editing

- Stitch settings, drawing tools, hoops and machine controls follow the
  unit selected in the status bar. Switching units keeps the design the
  same size.
- Turn on **View › Rulers** and drag from a ruler to place a guide.
  With Select, drag to move it, Shift-drag to rotate it, or double-click
  for precise settings. Points and shapes snap to guides and their
  intersections. Drag a guide back to a ruler to remove it.
- Adjust polygon sides, star points and inner size after drawing a shape.
  Editing individual points turns the shape into a regular path.
- If one virtual division on a satin can't be used, ZigZag leaves out only
  that one, shows it in red and says why. The others keep shaping the
  stitches.
- In **Trace Image**, compare the original, edited and traced views.
  **Remove background** handles plain backgrounds and more complex
  scenes. If ZigZag can't find a subject, it keeps the whole image
  and tells you why.
- Choose from four local background removal models and adjust the mask
  without running the model again. **Line Drawing** is a choice of its
  own beside **Shapes** and **Photo**, with **Sketch**, **Ink** and
  **Outlines** alongside **Threshold**. Thanks to
  [@MJLHThomassen](https://github.com/simpsoka/zigzag/pull/115) for
  the models, mask cleanup and line drawing methods.
- **Ignore specks** starts at 0.5 mm, down from 1 mm, so traces keep small
  details such as the highlights in an eye. Raise it if a textured
  picture comes out with too many pieces and trims.
- Each part of a new trace can be selected and edited straight away.
  To change the trace itself, choose **Undo** once, then **Edit Trace**
  to reopen the original picture, crop, color adjustments and saved
  background mask. **Apply** keeps its position, scale, rotation and any
  threads you changed.
- **Crop** shows a yellow box with handles on the picture. Drag a handle
  or side, move the box, or draw a new one, then choose **Done**.
  Nothing is cropped until you do.
- Hue, saturation and brightness are in a popover beside **Crop** on the
  picture.
- Double-click a photo to reopen its picture and settings the same way.
  **Convert to Stitches** turns it into stitches you can edit one by one.
- In Transform, find Center and Fit under Hoop. Flip contains the two
  flip actions. Duplicate remains in Edit.
- Collapse panels from their headers and reopen them from the icon strip.
  Buttons show a single tooltip.
- With Lasso or Direct Selection, select several points on one path and
  press Delete or Backspace, or choose **Edit › Delete**, to remove them
  in one undo step. Direct Selection highlights anchors and handle ends
  as you hover and changes the cursor over curves and corner widgets.
  Reported in issue 110.
- Holding an arrow key makes one undo step. Holding Delete after
  removing a point keeps its parent object intact.

### Lettering and appliqué

- Multiline lettering finishes one line, including its underlay, before
  starting the next. Rotating the text preserves the line order.
- **Lettering › Convert › Separate Letters** replaces Direction › By Letter.
  Adjust stitch directions on individual letter shapes. Undo the conversion
  in one step or use **Type › Convert to Text** after reopening the design.
  Edits to individual outlines don't carry over to the restored text.
- Hover over a disabled **Kern** field for instructions. With the Type
  tool, click between two letters or select multiple letters on a line.
- **Object › Break Apart Appliqué** and **Sew Appliqué Steps Together**
  now work on text, including text selected with other patches. Each
  letter becomes a separate piece, so One Piece at a Time stops for
  each letter's fabric. **Type › Convert to Text** restores the text as
  one appliqué in the cover thread color. Reported in issue 97.
- **Type › Create Outlines** keeps the thread color after saving and
  preserves recent changes to other objects.

### Stitches and sewing order

- New stitch type: **Couching**, for yarn sewn down with Brother's
  couching foot "Y" (Stellaire XJ2/XE2, Luminaire). Small triangles,
  each pointing the way the line is sewn, hold the yarn down. Set
  **Spacing** and **Width** in the Stitch panel. On a filled shape,
  **Shape** couches its **Outline** or **Fills** it with rows of yarn.
  The machine stops and cuts the thread before each line of yarn and
  after the object, so you can lay and cut the yarn. Fit the foot and
  slow the machine to 350 stitches a minute yourself. Contributed by
  Maarten ([#116](https://github.com/simpsoka/zigzag/pull/116)).
- **Ripple** is now part of **Contour**. Set **Coverage** to **Solid** for
  rows that cover the fabric, or **Open** for light, spaced-out rows.
  Designs that use Ripple open as Contour set to Open and sew the same.
- Fine-tune underlay density with **Row gap** for fills or **Zigzag gap**
  for satin. Smaller gaps give denser underlay. Expand the underlay
  and satin controls to adjust their detailed settings.
- In **Sewing**, choose one connection to the next object. Stop and
  Trim Before work independently. Clear a start or end point without
  changing the connection.
- Layers and Sequence show Stop alongside Trim After, Jump to Next or
  Run to Next. Click either icon to change that object's actions.
  **Always Show Trims** is now **Always Show Sewing Actions**.
- Drag a purple join with Select or Direct Selection to adjust automatic
  satin columns. **Virtual Divisions** is also available from Edit Stitches
  before you change needle points. Duplicated divisions use the existing
  stitches to fill in missing directions. Reset restores suggested joins.
- The satin Threads row shows the first color even with one thread.
  Click the swatch to choose a thread. On touch screens, satin direction
  lines are easier to grab.
- Choose Round, Flat, Oval or Tapered in the Brush toolbar and change
  the profile in Stitch. Brush strokes keep their widths when rotated
  or flipped. Paste Style carries the brush. Agents can set `satin_brush`.
- **Fill Style** shows stitch previews for Tatami, Natural, Fur and
  Thread Painting. Expand a style to adjust Stagger, Randomness, Feather
  and Edges. Inside shortens rows and Outside extends tips past the
  outline. Existing fills default to Inside. Automatic connectors stay
  under the solid part of the fill.
- Choose **Double** for running stitches in Stitch, the outline bar or
  the Brush tool to return to the starting point.
- Density Map and Issues measure overlapping square millimeters. The map
  marks the peak and still shows small spots that Issues now omits when
  they cover less than a square millimeter and barely exceed the limit.

### Browse, files and machines

- Browse previews SVGs and highlights selected rows in blue. Drag or
  Shift-click to select multiple designs, then open them in tabs or
  choose **Send to Device**. The selected designs appear first in
  **Send to Machine**. Send them together on supported USB drives or
  one at a time on other connections. ZigZag waits for ejection to finish.
- Browse checks saved designs against the machine's configured hoops
  and reported sewing field. Conversions use its tie-offs and minimum
  stitch length. Fit checks include tie-ins and tie-offs. Files already
  in the machine's format keep their original stitches.
  ZigZag blocks incomplete EXP and JEF files from sending.
- Find **Tie-ins & tie-offs** (formerly **Locks**) under **Settings ›
  Machines › Stitches**, above the hoop sizes.
- Machine files open in the smallest of your machine's hoops that fits
  them, not always the 4×4 in hoop
  ([#119](https://github.com/simpsoka/zigzag/issues/119)).
- SVGs from Ink/Stitch keep its manual stitches, running stitch length
  and passes. A machine file brought into Inkscape by Ink/Stitch now
  sews its stitches as they were, instead of splitting long ones
  ([#118](https://github.com/simpsoka/zigzag/issues/118)).
- Open, browse and place Zeng Hsing ZHS (HSING12) files with their
  thread colors, names and stitching order. ZHS is import only.
- EXP imports use thread colors from a matching `.inf` file in the same
  folder. When an EXP or DST lacks colors, each section gets a distinct
  placeholder so unrelated sections stay separate. Group Colors explains
  how to assign matching threads.
- Added profiles for Necchi Logica NCH01AX and NCH05AX, Necchi Creator
  C2000, VERITAS Florence and VERITAS Isabelle. For the NCH01AX, convert
  to ZHS in the vendor app before copying to USB. The other four offer PES.
  Send opens the PES save dialog for C2000, Isabelle and Florence. Copy
  to USB for C2000 or Isabelle, or import in MyPatterns for Florence.
- NCH05AX MyPatterns Wi-Fi is experimental. Find a machine on the local
  network, test the connection, then confirm a transfer separately.
  Files include machine tie-ins and tie-offs and split long stitches.
  Physical firmware compatibility is unverified. Use **••• › Connect to
  a Simulated Machine** to practice offline. The Brother Innov-is NV880E
  Wi-Fi profile is also untested.
- The shared Skitch PP1 window shows connection steps on the right.
  The title bar groups the menu and minimize buttons with Close.

### Copying and color fixes

- Paste SVG artwork as editable objects, including designs with clones
  and symbols from Inkscape and older Illustrator versions. Symbols sized
  in percentages open at the correct size. Copying and pasting thousands
  of clones is faster.
- Pasted and duplicated objects keep thread colors from stylesheets,
  groups and gradients. Pasted gradients retain their colors even when
  the destination contains another gradient with the same name.
- Copying machine files with many stitch runs is faster. Pasting a whole
  file into a blank document with the default minimum stitch length
  preserves shorter stitches. Group Colors confirms layer reordering
  even when the sewing plan already grouped the threads.
- Fixed a 0.1 mm shift between colors in some VP3 files.

### Languages

- Vietnamese, Hindi and Bengali are available in **Settings › General ›
  Language** and the Windows installer. Feedback on these first
  translations is welcome.
- Design issues explain the problem, its location and how to fix it in
  all 14 supported translations.

### Community feedback

Thanks to Maarten ([@MJLHThomassen](https://github.com/MJLHThomassen))
for the detailed reports and suggestions that shaped this release.

- He suggested [editable stars and polygons](https://github.com/simpsoka/zigzag/issues/101)
  and [rulers and guides](https://github.com/simpsoka/zigzag/issues/103),
  and pointed out [hard-to-find panel controls](https://github.com/simpsoka/zigzag/issues/105)
  and [duplicate tooltips](https://github.com/simpsoka/zigzag/issues/106).
- His [lettering feedback](https://github.com/simpsoka/zigzag/issues/107)
  helped improve multiline sewing order, Separate Letters and the Kern
  tooltip. His [stitch and pattern suggestions](https://github.com/simpsoka/zigzag/issues/108)
  covered motif editing, underlay density and clearer sewing controls.
- He proposed [image adjustments and line drawing](https://github.com/simpsoka/zigzag/issues/109)
  and [reopening a saved trace with its original picture and mask](https://github.com/simpsoka/zigzag/issues/114).
- He requested the [contributing guide](https://github.com/simpsoka/zigzag/issues/100)
  and shared [Windows build timings](https://github.com/simpsoka/zigzag/issues/113)
  that helped us document faster ways to test Studio changes.

## 0.1.22 — 2026-12-12

- A satin's stitches can be turned by hand. Select a satin and yellow
  lines show the way it's sewn now, about one a centimetre: drag an end
  to tilt one, or its middle to move it, and the stitches turn between
  its neighbours. Letters with arms, bars and holes (an A, an e, an O)
  work the same way: each line turns the stroke it's over. The lines look
  and work as a fill's direction line does, with the Angle tool (G) or
  Direct Selection (A).
  In the Stitch panel's new Direction row, Add Line puts a line in the
  widest gap and picks it, and Reset goes back to automatic. With the
  Angle tool, click the satin to place a line or drag across it to draw
  one (Shift: 15° steps). A line drawn or tilted over another takes its
  place. For text, By Letter in the Lettering panel makes each letter a
  shape to turn.
- Wide, organic and rough-edged shapes that fell back to a fill can be
  sewn as satin with stitch directions drawn across them, and Virtual
  Divisions, in the bar above the canvas, part a shape where its stitches
  should turn sharply. The outline stays one shape. The Pen has a Satin
  mode for drawing one. A line that can't be used is shown in red, the
  canvas and Issues say why, and the others still count; Issues also
  marks rows that cross a gap. See docs/satin-path.md, and
  examples/satin-path-letters.svg to try it.
  Thanks to wesleydanieell (PR 95).
- Satin stems and bars with flat ends are sewn corner to corner, straight
  across. Some began in a fan from the middle of the end, which piled
  stitches there and left a corner rounded: an l, an I, the stems of an H,
  a slab serif, a rectangle.
- Create Outlines keeps letters whole in fonts that draw them in
  overlapping pieces: the overlaps came out as small holes, and the
  letter could be filled instead of sewn as satin.
- Saving, closing or quitting while a path is being drawn with the Pen,
  Curvature or Column tool finishes the path first, so it's saved or asked
  about instead of lost. Close and Quit carry on once Save As has written
  the file. After Save As, undo and redo stay with the new file instead of
  going back to the old one.
- Clicking into text and out again without changing it no longer adds an
  undo step, clears Redo or marks the design as changed.
- Moving an object off a fill shows the fill's own stitches where it was,
  from the moment you drag until the new stitches are in, where a patch
  of flat color stood in for them. A layer that was covered whole shows
  again too.
- Stitches follow lettering sooner as you type, kern or change the font,
  and aren't planned a second time when you finish.
- Send to Skitch checks where the stitches really are every time, against
  the hoop and the machine, also when an agent sends or the hoop warning
  was hidden: too big, or (unless Centered) partly outside, isn't sent.
- Issues points at the gap that's too narrow, and "Thread piles up" names
  the object that took it over the limit, not the first one sewn there.
- A design review tells an agent every issue, not the first 30, and where
  each is, if it's in one place. A renamed or reordered object's old
  issues aren't reported to it as new.
- Dragging is smoother in designs with many objects. A dragged shape no
  longer snaps to its own outline or to hidden objects, and clicking a
  group leaves its locked and hidden objects alone.
- Lessons can be practiced on a copy: ask the teacher to, and your design
  stays as it is. The teacher knows your own keyboard shortcuts, what's
  available in the window as it is now, and worked examples for guided
  satin, patches, inlays and lettering on a path. Going back a step puts
  back the hoop, guides and view as well as the shapes. Changing a later
  step while a lesson is paused no longer skips the ones before it. A
  draft made for another design or selection isn't shown on this one.
- A lesson drawn over a picture shows the picture on the canvas, faded, as
  soon as the teacher has it, while the lesson is being written. The whole
  drawing is tried out of sight first; once every part can be drawn, the
  first ones are shown while the teacher writes the rest. Pictures with
  fur, leaves and other ragged edges are drawn by as many points as they
  need (their lessons stopped with "did not create the expected outline").
  A lesson is 50 steps at most: a busy picture is drawn without its
  smallest details.
- Lessons play at 4× and 8× too: the speed on the lesson's bar.
- End on a lesson's bar stops the teacher as well. It went on reading and
  planning until it next had a step to show.
- The browser editor's engine (zigzag-embroidery/editor) is built on the
  editor the desktop and iPad apps share. Any of their commands runs in
  it by name (`run_tool`), and Fix Issues is in it: what each issue's
  fix would do, one fix, or Auto-Fix All. Copy, Paste, Copy Style and
  Paste Style are in it as well. It's about a quarter larger (2.5 MB
  gzipped).
- Object › Sew Appliqué Steps Together has two ways now. All Fabric at
  Once is as before: every placement line, a stop, every tack-down, a
  stop, every cover. One Piece at a Time stops after each tack-down
  instead, so each piece of fabric is laid down and tacked before the
  next, for pieces that would shift or that cover the next one's line.
  Choosing the other on steps sewn together already changes only the
  stops. Asked for in issue 97.
  Any cut or join you've given a step since is kept.
- When the stitches can't be worked out after an edit, ZigZag no longer
  exports, sends or shares the last plan as if it were the design as it
  is now: it says so instead. Fix Issues takes back a fix that leads
  there, and one tab's trouble no longer shows in another. A save to the
  cloud still goes up, and says the stitches didn't.
- Exports replace the old file only once the new one is whole, so a full
  disk or a pulled USB drive can't leave half a file where a good one
  was. A BERNINA .inf file that can't be read is left alone.
- PES and PEC hold 256 colors at most and VP3 holds 255, stops included: a
  design with more is refused in those formats, where the color count used
  to come out wrong. A PES with more than 65,535 stitches in a row is
  written right, and a design with more jumps and rows than a PES can list
  is refused, with PEC suggested instead.
- Export All Formats leaves out the formats a design doesn't fit, writes
  the others, and says which and why in README.txt. If the folder still has
  an older file in a format left out, nothing is written and ZigZag asks
  for a new folder or a ZIP, so old and new designs aren't mixed.
- Machine files are written faster, and a big design being edited while
  it's planned uses less memory.
- Production worksheets are made in about half the time, and checking a
  design is quicker.
- Setting a jagged shape (one with a zig-zag or roughened outline) to
  Satin no longer takes many seconds to plan: ways of sewing it too wide
  for any satin are passed over instead of measured one by one. It sews
  the same stitches.
- Traced designs and other fills with detailed outlines plan faster,
  most of all in the browser: the way from one part of a fill to the next
  is found without measuring the whole outline each time. They sew the
  same stitches.
- In the browser, designs open much faster, those with many satin shapes
  most of all (one went from 7 seconds to 2): distances are measured
  without arithmetic browsers are slow at. The stitches are the same.
- While a picture is first traced, the Trace Image window shows the
  picture, faint, under "Tracing…". It showed bare cloth, with a spinner
  that couldn't be seen on white in dark mode.
- "Looks like small lettering" no longer comes up for a jagged shape whose
  outline crosses itself: the specks that leaves, too small for a stitch,
  aren't counted as letters.
- The Brother Innov-is F580 is in the machine list, with its hoops, tried
  on the machine itself. Files reach it over USB or Wi-Fi (type its IP
  address if it isn't found). Thanks to 3komma3volt (PR 94).
- The German translation has been reviewed and corrected, by 3komma3volt
  (PR 94).
- Agents can shape curves: edit_path sets a point's handles, and adds a
  point anywhere along a segment without changing its shape.

## 0.1.21 — 2026-12-10

- A design kept in iCloud (or another cloud folder) whose file isn't on
  this Mac yet no longer freezes the app while it downloads: it's read in
  the background and opens in its own tab when it's here. That includes
  a tab reopened at launch, which could leave the window not responding
  from the start.
- Share looks like the iPad's: the design's picture, big, with who can
  see it in a line under it and a wide Get Share Link button. Who can
  see it is a button in the corner; Name, License, Downloads, how long a
  link works and an order's status are under the gear beside it, with
  Delete from zigzag.diy. While a design goes up the button itself
  says Sharing…, with the spinner in it, and can't be pressed again.
- Layers and Sequence menus have Show All and Hide All, to show or hide
  every object in the design at once.
- Issues show exactly what's wrong, and are put right from there. Point
  at an issue in the list and the stitches it's about light up on the
  canvas: each stitch too short or too long, the piece between two cuts,
  the run of tiny stitches, the needle points piled up with the stitches
  coming to them, the squares of thread piled thick, the jump left
  uncut, the thread showing on top. Fix All works in the background, so the window doesn't stop while a big design is planned again after each fix. Settings › Checks: Use Usual Limits is now called Reset to Defaults. Fix All in the Issues header, Auto-Fix All in its menu and Object › Fix Issues all make every issue's first fix (the one in blue) as one undo step. The Issues menu's Show Hidden lists the issues hidden in the design too, greyed, each with Unhide. Each issue is one tidy row: its name with small icons (view, ask your agent, about, adjust limit), what's wrong, and its fixes on one line. Where the stitches themselves are wrong (pieces too short to trim, tiny or long stitches, bunched holes), viewing it opens the object's stitches to edit with the needle points at fault picked and the bad stitches lit. Click it (or its eye) to go through the issues
  one at a time: its object is selected, the rest of the canvas fades
  back, the view goes to the worst place (at least 10 mm across, so you
  see where it is), and a bar at the foot of the canvas says which this
  is and what's wrong ("3 of 7 · trace 3: 2 stitches, 2.0 mm between
  cuts"), with arrows on to the next place, then the next issue, and
  back. Beside it, and on each issue in the list, are the ways to fix
  it, for you to choose: Use Run, 55% Bigger or Remove for an object too
  small to fill; Use Satin or bigger for a narrow fill or small letters;
  Widen for a satin too thin (a line's width, or a shape's outline
  grown a little all round; not text, which wants a heavier font), with
  its thin parts lit up on the canvas; Split Stitches or Use Fill for a
  satin too wide; Remove Pieces (the slivers taken out of the object's stitches) or Connect for pieces
  too short to trim; Turn, Bigger Hoop or Shrink to Fit for a design too
  big for its hoop; and the rest by what they do (the usual one first,
  in blue). Each fixes that one issue alone, as one undo step, and is
  taken back if it leaves things worse or changes nothing (and then isn't offered for that issue again); one that leaves the issue
  there says so (a crescent's points stay thin however wide it's made). Fix All, in the list's header,
  makes the usual fix of every issue, as Fix did. Fix by Hand, which goes into the object's
  stitches with the needle points at fault picked, to move or take out;
  and Ask, your agent asked about that one issue. After a fix it goes on
  with what's left. The Shapes view changes to Stitch Lines to show the
  stitches. Esc, or the bar's ×, puts it away. Under each issue, About
  Issue opens its page of the guide and Adjust Limit the limit it was
  found by. Thanks to Nick, whose careful reports are behind this and
  much of the Issues work in this release, and behind Edit Stitches for
  appliqué, Break Apart Appliqué and the needle point menu before it.
- Appliqué: the satin cover takes a Position (Stitch panel, under Cover,
  with every setting shown), to sit a little outside or inside the cut
  edge. It goes only as far as keeps the fabric's raw edge and the
  tack-down under it: 25 to 75% on the stock 3 mm cover, less on a
  narrower one. The placement line and the tack-down stay on the edge,
  and the cover's underlay goes with the cover. From artapo's #90.
- Settings › Checks: where Issues draws the line is yours now, for every
  design: the narrowest and widest satin, the smallest and narrowest
  fill, the smallest letters, the narrowest gap, the longest jump left
  uncut, the shortest piece between cuts, the thickest thread, and the
  room at the hoop's edge. Beside them, your machine's longest and
  shortest stitch. Limits only decide what Issues says (and what Fix
  Issues fixes): they never change a stitch. Each issue they decide
  links to its limit. Import… and Export… read and write them as a
  stitch limits file, plain JSON described in docs/stitch-limits.md, so
  a shop can hand its limits to whoever digitizes for it, and
  `zigzag check --limits shop.json design.svg` says whether a design is
  within them (exit status 1 if not). Narrow satin is no longer kept in
  each design; a file that set it is read as any other.
- Issues: About Issue under an issue opens its section of a new guide on
  zigzag.diy (what it is, why it matters on the machine, how to fix it,
  with a picture of it sewn before and after), in ZigZag's language. The
  list's menu has Hide All, for issues you've decided to leave: they're
  kept with the design, and neither Fix Issues nor an agent touches them
  (Unhide brings them back), and Checks Settings….
- Issue messages are shorter: what's wrong, the numbers, and what to do.
- The Document panel's Group threads box shows only when a design has
  grouping off: on is what nearly everyone wants.
- For other web projects: ZigZag's machine-file engine as a WebAssembly
  package for JavaScript (`wasm/`). It reads, checks, fixes and converts
  PES, PEC, DST, EXP, JEF and VP3 files in a web page, a Worker or Node,
  with nothing uploaded: 380 KB, 127 KB compressed. Each release has it
  attached as `zigzag-embroidery-<version>.tgz`, built and tested from
  the release's tag (its outputs have to match the app's byte for byte).
  Reading Coloreel's CSE files is now a build feature (`cse`, on by
  default), which the web package leaves out for size.
- Fix Issues: the Issues list's Fix button (and Object › Fix Issues)
  now fixes what has a sure fix by itself, with no agent: a fill too
  narrow for its stitch type in Satin, a speck or a thin stroke satin in
  Run, a satin too wide split, satin needle holes spread with short
  stitches, tiny stitches joined, overlaps not sewn twice, long uncut
  jumps cut, and the design centered or turned to fit the hoop (or, too
  big for it, moved to a bigger hoop of its machine). Lettering is never
  turned into Run, stitches edited by hand are left alone, and a fix
  that makes things worse is taken back. One undo step. With an agent
  set up, Ask beside it has ZigZag fix those first and asks the agent
  about the rest; agents have it as `fix_issues`, their first pass.
- No stitch shorter than 0.3 mm by default (it was 0.1 mm), so a file
  from ZigZag passes a shop's pre-flight check with nothing short in it.
  Where a fill's rows would turn in a stitch under that, every other row
  starts a hair inside the edge (still reaching it, with the pull
  compensation), so fills are sewn as before: toward their end point,
  with no more cuts. Other short stitches are joined to their neighbors,
  a dot too small for a stitch is sewn as a dot of 0.3 mm stitches, and a
  machine file rounds a stitch the other way rather than let rounding
  make it short. A design that never set its own shortest stitch is sewn
  this way when it's opened; set Min stitch in Settings to go back. A
  machine file opened by itself keeps every stitch as it came.
- View › Density Map shows thread the way Issues weighs it: yellow where
  there's over 12 mm of thread in a square millimetre (about three
  layers), red past 20 (your Thickest thread, in Settings › Checks),
  where Issues says thread piles up. The status line
  says how much of the stitching is yellow and red.
- Issues says when a design comes within 3 mm of the hoop's edge, and
  when a design too big for the hoop would fit turned a quarter turn.
  Jumps over 12.1 mm left uncut (in a file brought in) are a warning.
- An agent working from elsewhere is no longer told what's on screen in
  the window (gui_guide's screen topic), only about the design it was let
  in to: the window can show your account, file names and the Agent
  panel's chat.
- Group threads keeps together what's sewn as one: columns sewn as a
  single satin (a letter broken into columns) are no longer parted by
  another thread, which sewed them as separate satins, and an object set
  to run or jump on to the next keeps the next, instead of losing the
  join or running to something else.
- A PES or VP3 file with a stray control character in a thread's name or
  number opens again (it did in 0.1.19), with the text up to there.
- An edit made while a point is still being dragged (a nudge by the
  arrow keys, Transform Again) ends the drag, as before 0.1.20: letting
  go no longer undoes the nudge, or reshapes the copy just made.
- A copy built from source no longer waits 8 seconds to sew a design
  whose lettering names a font that isn't installed, and says at once
  that the font is missing.
- The file that lets you change or delete pages shared while signed out
  is on disk before it replaces the old one, so a power cut can't leave
  it empty.
- The Brother BP1530L is one of ZigZag's machines, sewn on from ZigZag:
  its 26 × 16 cm frame and the three smaller ones its manual lists, PES
  files, and Wireless LAN to send them.
- Send to Machine keeps looking for a Wi-Fi machine that doesn't answer:
  while the window's open with none found (or not the one chosen), it
  searches the network again every 20 seconds for up to 10 minutes, as a
  machine just switched on can take minutes to join the network (a
  BP1530L takes several). It looks quietly: No machine found stays as it
  is until one answers, with "Still looking…" under it while it does.
  `zigzag wlan find --wait SECONDS` does the same.
- A machine of yours that ZigZag now comes with stays among your
  machines: one made in Settings under the same name (a Brother BP1530L)
  left the list once ZigZag had its own, and ZigZag's now takes its place.
- European machines: W6 Stickmaschine 1000 and its EU7 unit, JUKI QVP
  SAI, Toyota EXPERT ESP9000 and 9100, BERNINA 9 Series (B 990) and E 16
  PRO, bernette 59, and PFAFF creative icon 3, performance 950,
  expression 750, elevate 680, sensation pro II and expect 350. BERNINA's
  5, 7 and 8 Series name current models and gain the Small hoop.
- A wide satin's underlay is split as its top stitches are (at the
  longest stitch when Split is off), so no underlay stitch is longer than
  a machine sews as one. Top stitches split automatically are never
  longer than the split length (the stagger could leave one a third
  over).
- Skitch: Not paired shows in the status bar for 30 seconds, then the
  plain machine icon, as a lost connection does.
- Linux: the download has a menu entry, an AppStream listing and the
  app's icons, and a file opened from the file manager opens.
- Windows: the installer's Simplified Chinese is listed as 简体中文, no
  longer as a second English that could set ZigZag to Chinese. An update
  offers Windows' own language again, not the one the last install was
  run in, so one that came up in Chinese is put right by updating.
- The Density Map no longer takes half a gigabyte for a stray stitch far
  from the design.
- For web projects: the web package also has the engine app.zigzag.diy
  runs, as `zigzag-embroidery/editor` (documents, planning, lettering,
  machine files, Edit Colors), and each release updates the web app.

## 0.1.20 — 2026-12-08

- Trace Image keeps a picture's shading and leaves no gaps. Shaded art
  (a cartoon face, say) is posterized instead of traced as a flat logo,
  which took its shadows for the blur along an edge and split them
  raggedly between the colors either side. Flat logos' shapes are cut
  apart exactly where they meet, so no cloth shows in a line along an
  outline. Thin slivers along an edge join the neighbor they belong to
  instead of leaving a hole, and any spot no shape covers takes the color
  around it. Remove White Background takes the background only: on a
  picture with a background of another color, eyes and highlights are
  sewn in white, and a light gray is no longer taken for white.
- Trace Image: choose the threads in a Threads menu (the picture's own
  colors, any of your charts or your palettes) in place of the one-chart
  checkbox. It starts on the chart chosen in Settings › General › Charts,
  when there is one.
- Opening a picture no longer freezes ZigZag while the file is read: a
  file in iCloud that isn't downloaded yet can take minutes to arrive.

- Change any keyboard shortcut in Edit › Keyboard Shortcuts… (also a
  button in Settings › General). Tools and Menu Commands each list every
  command, with a key or without one, folded by menu; search by name or
  by key, or show only the ones with a key or the ones you changed. Click
  a command's key and type the new one. A key another command has asks
  first: Take It moves it over. Undo steps back, Restore Defaults puts
  them all back, and Cancel undoes what the dialog changed. Menus and
  tool tips show your keys. Thanks to wesleydanieell for the shortcut
  list and key handling this is built on
  ([#86](https://github.com/simpsoka/zigzag/pull/86)).
- Choose the thread charts you use in Settings › General › Charts, and
  ZigZag shows only those: the thread picker's palettes and thread kits,
  search, In Other Threads (gone with one chart), Convert Threads (no
  menu with one chart), and the names in the Threads panel, the Sew
  screen and the worksheet. A color that is exactly another maker's
  thread is named from your chart instead. Typing another maker in
  search ("madeira 1147") still finds it, to look up a bought design's
  thread sheet. A file opened in its own threads keeps their names until
  you convert it. All Thread Charts, the default, shows every chart as
  before. Your charts follow you to your other computers when signed in.
- New Position setting for a satin stroke or a satin border (the Stitch
  panel's Position row under Width; `satin_position_pct` in the agent
  tools): where the column sits on its line, 0 to 100%. At 0 it is all
  outside the edge, at 50 centered on it, as before, and at 100 all
  inside. On a closed shape, 100 is inside whichever way it was drawn,
  and a hole's satin stays in the shape too. On an open line, 100 is left
  of the way the line runs, so a line drawn left to right goes up.
  Mirroring an open line keeps its satin on the mirrored side; Reverse
  Direction, Join, and the Pen drawing on from a line's end or onto one
  keep it on the side it was, as does closing an open line. Unset sews
  as before. Thanks to artapo, who built it
  ([#83](https://github.com/simpsoka/zigzag/pull/83)).
- Type in Embrilliance BX fonts. Open or drop a .bx file, or click the +
  beside the font menu (in the Lettering panel and Add Text), and it's
  kept with ZigZag's fonts, listed in the font menu and marked. Lettering
  set in one is still text: retype it, align and kern it, put it on an
  arc or a path, use it in Export Names. Its letters are sewn as they
  were digitized, set edge to edge at the size they were made; the panel
  says when they're scaled past 80–120%. The design keeps the stitches,
  so it sews where the font isn't installed, and what a letter is sewn
  over is cut away only where it's stitched (an o keeps its eye). BX
  fonts made of shapes aren't read.
- Add a TTF, OTF or TTC font from the same + button, File › Open or a
  drop. The text in hand is set in it at once (Add Text's, or the
  selected lettering's), and fonts added since ZigZag opened have a blue
  dot in the font menu. A file that isn't a font can't replace one you
  added before.
- Link Letters: in the Text panel's Link row, Jump or Run, and how far
  apart letters may be (3 mm to start, up to 20). Letters that close are
  sewn on from one to the next without a cut, by a jump to snip or a run
  hidden under the next letter, each letter finished beside the next. A
  four-line text at 15 mm went from 57 cuts to 35 in Arial. Off, nothing
  changes. Agents have `link` and `link_mm` on add_text and edit_text.
  Thanks to artapo for the idea
  ([#71](https://github.com/simpsoka/zigzag/pull/71)).
- Satin letters are cut into better columns: a stroke that only curves
  (s, c, a J's hook) is one column along its spine, a column that ends
  on a flat edge starts square across it, and a stem an arch leaves (h,
  n, m, u) is one straight column with the arch ending against it. Each
  is kept only where the letter sews no worse. Thanks to artapo, who
  built it ([#70](https://github.com/simpsoka/zigzag/pull/70)).
- File › Browse…: Cloud Designs has a This Computer side, a folder tree
  and the folder as a gallery of pictures (or a list) of every file
  ZigZag reads, with its size, stitches, colors and trims on hover.
  Click to open; Place and Show in Finder are in each file's menu. The
  pictures are drawn in the background, only for what's in view, and
  kept for next time. Signed out, Cloud Designs says what an account
  gives you, with Sign In
  ([#68](https://github.com/simpsoka/zigzag/issues/68)).
- 21 more thread charts, Marathon Rayon and Polyester among them. Find a
  thread by maker and number in the thread picker ("madeira 1147",
  "isacord 700"); In Other Threads lists the nearest thread in every
  other chart. Threads panel › Convert Threads… lists every thread in
  the design beside its nearest in the chart you choose (or one of the
  next four), converts them in one step, and copies the list.
- The thread picker is laid out again: the thread at the top, then the
  palette's row (its chooser, Search beside it, Swatches or List), the
  palette, In Other Threads and Custom Color. A search lists the open
  palette's threads first, then your chart's, then the rest, and finds
  threads as soon as you start typing a color's name.
- Edit › Edit Colors › Recolor Artwork… (also in the Threads panel's
  menu): every thread in a row beside the thread it becomes. Click a new
  thread to choose another, or fill the rows from a preset (the main
  color in other hues, Pastel, Vivid, Soft, Autumn) or Shuffle; keep
  whites, blacks and grays, and choose the chart they come from. The
  canvas shows the new threads as you go, and Recolor is one undo step.
  With objects selected, only they change
  ([#82](https://github.com/simpsoka/zigzag/issues/82)).
- Machine files open in their own threads. A PES (from version 5) or a
  VP3 names the real threads it was made with: Madeira, Gunold or any
  other maker, with their numbers and names. Those are the threads now,
  not Brother's nearest, and the Threads panel, Sew screen, Sequence
  and worksheet name them as the file did. After recoloring, the Threads
  panel's Restore Original Colors puts them back. A DST or EXP has no
  colors, and the Threads panel says so
  ([#81](https://github.com/simpsoka/zigzag/issues/81),
  [#82](https://github.com/simpsoka/zigzag/issues/82)).
- File › Export starts with your machine and the file it reads, "JEF
  (Janome Memory Craft 550E)…" (⌘E). Export's save panel opens where the
  last export went, so a USB stick chosen once is where the next file
  goes.
- Fewer thread changes: ZigZag now groups each thread's objects in as
  few blocks as the layering allows, for every design. Two objects of
  different threads keep their order only where they're sewn over each
  other or within half a millimetre. 39 real designs went from 316 color
  blocks to 262, none more. Document › Sewing › Group threads, on to
  start, sews a design exactly as listed when turned off.
- Fewer trims: going on to an object's next piece or part, ZigZag takes
  the nearest it can reach hidden (under what's sewn later, along the
  outline, across the fill) rather than simply the nearest. Real designs
  went from 861 trims to 784, lettering from 129 to 121 (15 mm).
- Traced pictures come in the order a digitizer sews them: areas first,
  then outlines on them, then a border last, a thread at a time, each
  thread's pieces one object. Bands 1–5 mm wide become satin, and fills
  take the angle that cuts them into fewest sections. A logo went from
  21 color blocks to 5. Trace Image's Order for Sewing, on to start,
  keeps every piece its own object in the tracer's order when off, and
  the window says how many thread changes and trims the result comes to.
- Agents elsewhere: Settings › Agent › Allow remote agents (off to start)
  lets an agent you connect at zigzag.diy (Claude.ai's connectors, a
  cloud agent) work on the design in front while ZigZag is open and
  you're signed in. It can look, or look and change, as you allowed;
  never files on this computer, your machine or lessons. Settings lists
  each agent let in, with its access, when it last worked and a Revoke
  button, and the latest calls agents made.
- Settings › Agent › Exports: the folder agents save and export into when
  they're given only a file name (Documents/ZigZag to start)
  ([#78](https://github.com/simpsoka/zigzag/issues/78)).
- Drop an image anywhere on the Agent panel, or on the Agent's icon with
  the panel put away, and it's attached to your message; it attached
  only on the text box, and a drop from Finder opened the image as a
  design ([#77](https://github.com/simpsoka/zigzag/issues/77)). The
  paperclip button is gone: drop or paste an image instead.
- The Pencil, in the Brush group: draw freehand and get a smooth filled
  shape (hold Alt for a straight line, sewn as a run). Change its stitch
  type in the Stitch panel after.
- Brother Innov-is V3 LE, with its 200 × 300 and 200 × 200 hoops.
- On Windows, Antigravity signs in from the Agent panel as it does on a
  Mac, instead of in a console window where the address had to be
  copied by hand. The Agent stays open while a sign-in waits for its
  code.
- Signing in: Send Again asks for a new code a minute after the last,
  and a note says to check spam and the address's spelling.
- On Linux and Windows the window has ZigZag's icon, and on Linux ZigZag
  is in the applications menu with it
  ([#84](https://github.com/simpsoka/zigzag/issues/84)).
- Realistic thread: no more light dashes of fabric across dark fills
  where stitches meet, and no seam where a fill sewn in halves meets
  itself.
- A small shape cut by one on top of it keeps its holes and small
  pieces (a scaled-down logo's letter counters, the dot of an i); only
  the scraps the cover cuts off go.
- The Knife (and every shape fitted from points) keeps a long straight
  edge straight: a loop at a sharp point came back several times its
  size.
- Choosing another default hoop for your machine in Settings moves the
  empty document in front to it.
- A copy of ZigZag built from source, a fork's included, no longer
  contacts zigzag.diy or looks for updates: sharing, signing in, Cloud
  Designs and the font catalogue say it was built from source.
- Fixes found reviewing this release: a slider dragged back to where it
  started shows its stitches again; the Pen no longer joins onto hidden
  or locked paths, or reverses a path it only continued; arrow keys or
  Delete after undoing a point no longer crash; the marquee selects wide
  satins and a closed shape's last side; Escape calls off a drag before
  deselecting; ⌘⌃ shortcuts are kept apart from ⌘ on a Mac, and a
  changed Export shortcut is the one the menu bar uses; Recolor and
  Convert Threads close when you switch tabs; Copy List leaves Convert
  Threads open; a thread you pick in Recolor stays the one you picked;
  Cap order sews from the center out; Put on Path selects only the text
  put on it; Enter in Add Text's text starts a new line (⌘Enter adds
  it); the smallest spacing and stitch length allowed survive saving
  and reopening; the Claude Desktop setup text is valid on Windows;
  a revoked agent's relay waits before trying again.

## 0.1.19 — 2026-12-06

- Sew a photo as a photo. Trace Image has a Photo side next to Shapes:
  the picture is sewn in one thread, in rows across it, a satin where
  it's dark thinning through an open zigzag to a running stitch where
  it's light (the look Wilcom calls Photo Flash), with no trims. Choose
  the rows' angle and spacing, the contrast, light or dark fabric, and
  whether its plain background is left bare. It comes in as a photo
  object that keeps its picture in the design: make it bigger, smaller
  or turn it and its rows are sewn again, 1.6 mm apart as before, and
  its settings stay in the Stitch panel. Choose Manual Stitches to make
  it plain needle points. `zigzag photo in.jpg -o out.pes` does the same
  from the command line. Artwork whose layer is called "Photo" sews as
  it always did. Thanks to André Monteiro, who built it.
- Paste a picture copied in another app (a browser, Preview, a
  screenshot) with ⌘V, and the Trace Image window opens to trace it or
  sew it as a photo, and place it in the design. ⌘V pasted what was last
  copied in ZigZag instead, or nothing, and left the picture out.
- On a Brother Skitch the lock stitches hold. Where the thread starts,
  and either side of a cut, ZigZag sent eight stitches 0.2 mm each side
  of one point: on a T-shirt both ends of a stitch that short go
  through one hole, so the knot held nothing. A start came undone when
  its tail was pulled to trim it, and after a cut the thread often
  wasn't caught at all and the machine stopped with "upper thread".
  They're now the ones Brother's own app sends, read from a recording
  of Artspira sending a design to the machine: 0.7 mm, sewn out along
  the stitching and back, three times where a thread starts, once
  before a cut and at the end of the design (which had none), twice
  before a change of thread. What's sewn next covers them, and a
  thread's last ones lie back over its own stitches, not toward where
  the next thread begins. As in Artspira, a thread that starts more
  than 5 mm from where the last one ended is cut on the way there.
- File › Export Names…: one machine file for each name, for custom
  orders. Paste the names, one a line, or open a CSV (Etsy's export of
  sold items: its personalisation column, or Personalization: in
  Variations), pick the text they go in, the format, and a folder. Each
  name is set in that text's font, height and settings, centered where
  the text was, and written to a file of its own named with letters,
  numbers, - and _ only, as Brother machines hide other names (Zoë is
  Zoe.pes). Every name is checked as the list is typed: wider or taller
  than the hoop, letters under 5 mm, characters the font lacks, letters
  left off a path or an arc too short for it. The widest is previewed
  stitched, in the hoop. Agents have export_names.
- File › Export › Export All Formats…: the design as PES, DST, EXP with
  its .INF, JEF, VP3 and PEC, in a folder or a .zip, with a README saying
  which machines read which file and the threads in order, the worksheet
  and a preview picture: what a shop puts in a listing. Also `zigzag
  convert design.svg --all -o out/` (or `-o design.zip`).
- Share a design as a proof for a customer to approve: Downloads ›
  "Nothing: a proof to approve". Its page on zigzag.diy shows the design,
  its size, threads and stitches with Approve and Ask for changes, and
  what the customer says shows in the Share panel and the status bar.
  A shared design also has a Status (Work in progress, Proof ready,
  Approved, Stitching, Shipped, Completed) and a note for the customer,
  shown on its page as soon as they're changed.
- View › Actual Size (⌘1): 100% is the design's real size on the display
  it's on. The keys 1, 2 and 3 zoom to the real size and to two zooms of
  your own (300% and 600% to start, in Settings › General), about the
  pointer; the same key again goes back. The status bar shows the zoom,
  with a menu of zooms and a field to type one.
- Object › Break Apart Appliqué: an appliqué becomes three objects, its
  placement line, tack-down and cover, each with its own thread and place
  in the order, with the stops kept and sewn stitch for stitch as before.
  Object › Sew Appliqué Steps Together sews several appliqués' placement
  lines, a stop, their tack-downs, a stop, then their covers.
- Edit Stitches: right-click a needle point for Add Point Before and
  After, Delete, Underlay, Discard Edits and Done. A right-click there
  used to offer the object's menu, whose Delete took the whole object.
- Shift keeps Satin Column and Curvature points to 45° steps, as it did
  for the Pen; Alt held as a Brush stroke begins paints a straight line.
- Lessons draw pictures as a digitizer does: over a reference picture,
  which the teacher can have zigzag.diy make when it can't make its own,
  traced into parts drawn back to front, an ellipse with the Ellipse
  tool, a part cut from another with the Knife rather than its edge
  drawn twice, a part with a piece sticking out added and united.
- A lesson given in the Agent panel gets a card in the chat, with a
  picture of what it made, its steps, Open and Video, and is kept from
  the moment the card is there. Ask the teacher about a step from the
  lesson's bar (⌘K or the agent button opens it in a lesson), and page
  back through its answers. The bar's controls are laid out to play the
  lesson at the left and Split, Video and Ask at the right; it stays at
  the top and the canvas slides from under it. Pause stops a step where
  it is, Next goes straight to its end, and Split works at any point; in
  a split, Update makes your side the teacher's copy. Lessons start
  sooner, on a quick model at low effort unless you've chosen one, and
  are rehearsed in a third of the time.
- Fixes found reviewing this release: an off-center design stays where
  it was after recovery; a picture with a transparent background traces
  in place for a lesson; a design whose shared page was deleted can be
  shared again without changing it; signing in as someone else no longer
  shows the last account's cloud designs; ⌘V opens a picture copied in
  another app even after copying in ZigZag; Curvature and Satin Column
  previews snap as their clicks do; Paste Settings no longer copies
  another object's route, appliqué step or lettering links; Manual
  Stitches on a photo keeps hand-edited stitches and its outline; name
  lists can be tab-separated; file names Windows reserves (CON, AUX…)
  get a _.

## 0.1.18 — 2026-12-05

- Teaching mode: the agent shows you how a thing is done, in the window,
  instead of doing it for you or telling you in words. The mortarboard
  button under the Agent panel's message box turns it on; then ask for
  something ("make the sun a satin with a border", "how do I change a
  fill's angle?") and a lesson opens over the canvas. A pointer of the
  teacher's own, blue with a glow, moves as a hand moves a mouse: to the
  tool, which is outlined in blue as it's pressed, through the menus,
  which open as it presses them, to the panel, which it opens, unfolds
  or brings to the front of its tabs first if it has to, to the object
  on the canvas. The presses are real ones, so the design changes as it
  would under your own hand, and Undo takes it back. A note can come up
  beside a control as it's used, saying what it is or why that value.
  The lesson's bar says what each step does and plays the lesson
  through, pauses it, or takes it a step at a time, forward or back
  (back undoes the step), at half speed to double (the bar's 1×
  button); End ends it, and so does Esc while the pointer is moving.
  A lesson can open, place or trace a file: the agent names the file,
  since the system's file dialog isn't the teacher's to use, and the
  teacher waits for the trace before it goes on. A lesson belongs to
  the document it was given in: go to another tab and it waits there,
  paused, for when you're back. While it moves the window is the teacher's, but
  for the bar, and so the two pointers aren't taken for each other the
  teacher's carries a blue "Teacher" tag and yours a grey "You".
  **Split** on the bar puts the lesson beside your design: the teacher
  shows each step on a copy at the left, then your own design at the
  right is yours to do the same on, and the lesson changes nothing of
  yours. On a Mac the
  menus are the system's, over the window, where a pointer in the
  window can't go: while a lesson that uses a menu is open they're in
  the window's title bar too. Agents outside the app have the same
  tool (`teach`).
- You don't have to turn teaching mode on to be taught. Ask the agent
  how something is done, or why something is the way it is ("why can't
  this be satin, and how do I fix it?"), and it asks in the chat whether
  you want to learn it or have it done: **Teach me** opens a lesson,
  **Do it** makes the change. Say "teach" or "show me how" and it teaches
  without asking; ask plainly for a change ("make the sun satin") and
  it makes it without asking.
- Lessons reach more of the app. The teacher can zoom in on a spot or an
  object, as a pinch or the wheel does, before working on points too
  close to tell apart, and puts the view back after. It works in the
  app's windows and dialogs (Settings, Issues, Simplify, Clean Up, Trace
  Image), typing into a field there without setting off the dialog's
  main button, and it won't press a control that's under an open window:
  it closes the window in a step first.
- The lesson's bar is laid out anew. How far in the lesson is sits on a
  small badge (2/8) beside the lesson's name, with the step's sentence
  under it; and the controls have a row of their own under a rule: from
  the start again, back a step, play or pause, on a step, the speed,
  then Split and Video…. All of them are always there, greyed when
  there's nothing for one to do. When a step can't be shown the bar
  says what went wrong in a line, not everything else that's on screen.
- **End**, by itself at the right of the lesson bar's head, ends the
  lesson whatever it's at (a step half shown, a video being made) and
  puts the window back as you had it before the lesson: the tool you
  held, your panels as they were (the Agent panel among them), the
  canvas whole again and the view where it was. What the lesson did to
  the design stays, yours to undo; a lesson taken in Split never
  changed your design. An agent that was still giving the lesson is
  told it's over, and shows no more of it until you ask for something.
- When a step of a lesson can't be shown, what that step had done so far
  is undone, and the steps the agent then gives to put it right join the
  lesson that's open: its count goes on (step 6 of 9), where it used to
  start again at 1 of 1. The same when an agent gives a lesson in parts.
- Lessons draw with every shape: the teacher takes the Ellipse, Polygon,
  Star, Line or Rectangle by name from the Shapes tool's flyout (asked
  for "Ellipse", it used to be told there was no such tool). It finds a
  thread by its name alone ("Red" for the swatch Red (800)), and a step
  can hold 30 actions, up from 12.
- Asked to be shown how to design or draw something, an agent teaches it
  drawn with ZigZag's own tools, where one that can generate images
  used to make a picture and show how to import it. A lesson is about a
  picture only when a picture is what you asked about.
- The teacher gets through more of a lesson on its own. It presses a
  panel's More for a row that's put away under it. It doesn't click the
  stitch type an object already has, where a second click turns the
  object's stitching off (a lesson used to stop after "click Fill" on a
  new shape, which is a Fill already): it points at it and says so. A
  lesson put right while Split is on goes on as the same lesson, its
  steps counted on, and the teacher's pointer moves over to its half
  when Split is turned on.
- The teacher finds a layer's row wherever it is in its list. In a long
  Layers or Sequence list it scrolls to the row, and it opens the group
  or the color block the row is under. (A lesson on a traced design used
  to stop with "nothing called trace 25 is on screen in the Sequence
  panel": the row was further down the list.) It presses a row on its
  name, since the middle of a narrow row is its Stitch Type button, and
  it takes the object's own row where a group goes by the same name.
- A lesson is rehearsed out of sight before it's shown. When an agent
  hands over a lesson, a second ZigZag with no window plays it through,
  fast, on a copy of your design, with your panels and settings as they
  are. If a step can't be shown there, the agent is told which one and
  what was on screen, and puts it right before you come to it. If every step can, the lesson
  starts as before, a few seconds later (the status line says
  "Preparing the lesson…" meanwhile). The copy keeps nothing and reaches
  nothing: it has a settings folder of its own, and no file dialog,
  network, agent or machine, so a lesson is rehearsed up to its first
  step that saves, exports, shares or sends, and the rest is found in
  the window, as before. A lesson that names an object the design
  doesn't have is refused sooner still, without a rehearsal.
- The teacher is an agent of its own. The Agent panel now talks to two
  separate agents: the work agent, which makes and changes designs, and
  the teacher, which shows how a thing is done by hand. Each has its
  own conversation, its own instructions and its own tools: the teacher
  can read the design and give lessons but has no tool that changes
  anything, and the work agent has no tool for lessons and is never
  told about teaching. A message goes to the teacher while teaching
  mode is on, when you ask to be taught, or when you press Teach me;
  otherwise to the work agent. The panel still shows one chat, with a
  quiet line where the agent answering changes, and each agent is told
  in a line or two what the other was asked and answered since it last
  had the chat. A kept chat that's opened again is carried on by the
  work agent; the teacher starts afresh there. Agents of your own that
  connect to ZigZag from outside have every tool, as before.
- A lesson plays through by itself again, beside your own design
  (Split) too, where the teacher used to stop after every step. An
  Autoplay box on the lesson's bar turns that off: unticked, the
  teacher shows a step and waits for you to press Next Step. The box is
  remembered for the lessons after.
- Beside your own design, each side keeps what it has in hand: your
  tool and a path you're part way through with the Pen stay yours while
  the teacher works on its copy, and are still there when the lesson
  ends. They were shared before, so a path you had begun could be
  finished into the teacher's copy by its next tool and go with the
  copy at the end; and a tool you took on your turn was the one the
  teacher's next step was done with.
- Ending a lesson keeps the work on the canvas: beside your own design,
  what you did on your side (the teacher's copy goes); on the design
  itself, what the teacher did, a path it was part way through
  included.
- A lesson knows that stitch settings are set one object at a time.
  With objects of different stitch types selected, the Stitch panel
  shows Multiple and none of their settings, so a lesson that sets one
  selects the object alone first. An agent is told so when it reads the
  window, and again if a step of its lesson looks for a setting that
  isn't there for that reason. Beside your own design (Split), it's
  also told when your side still has several selected, so it can say
  that your Stitch panel has no settings until you select the object
  yourself.
- An agent can read the window before it writes a lesson: gui_guide's
  new `screen` topic lists every control in sight by its exact name,
  with its kind, where it is, which choice is the one chosen and what's
  greyed. A step that names a control nearly right is answered with the
  nearest names ("Brown": Dark Brown (058), Clay Brown (339)…).
- More that practice lessons with an agent turned up. A command in a
  submenu (Object › Path › Add Outline) is reached as a hand reaches it,
  straight across into the submenu, where the pointer used to cut over
  the menu's other rows and shut it. A lesson given while ZigZag's
  window is covered, minimised or hidden tells the agent it's waiting
  for you there (and the Dock icon bounces), where the agent used to
  wait two minutes and hear nothing. A step that fails says what it
  left open. And gui_guide's `screen` gives the window's unit (a size
  typed as "9 mm" is taken as that, whatever the unit) and the thread
  picker's threads by name. A thread far down a long chart (Madeira's)
  is scrolled to in the picker before it's clicked. A number typed into
  a dialog's field takes the place of what was there (10 typed into
  Rotate's Angle could come out as 100). And `screen` files each control
  under the panel it's really in, gives a number's box by its row's name
  with what it holds, and says how far an open lesson has got.
- The lesson bar gives a step's sentence more room and larger type, and
  once the lesson is done the sentence ends in a link, Play it again.
- The Agent panel is put away when a lesson starts, so the canvas has
  the room, and comes back when the lesson is closed.
- The teacher's pointer no longer comes to rest over the lesson bar's
  words: waiting for you, it slides clear. And once a lesson is done the
  pointer is gone, until the lesson is played again or goes on.
- A lesson taken in Split can be saved as a video too (Video… used to be
  greyed out there, which is always, for anyone who takes lessons
  beside their own design): the teacher's copy is filmed over the whole
  canvas, and your design is back beside it after.
- A lesson takes hold of a thread connection by the object it leads to,
  and stops with the reason where there's none (the thread is cut
  there), where a drag aimed at one by its position moved the object
  under it instead. The agent is told how a cut is saved by hand: a
  line drawn with the Pen, then Object › Thread Route › Route Thread
  Along Path.
- A lesson can be saved as a video, made to be shared. **Video…** on the
  lesson's bar asks for its shape and where to save it: an MP4 (on a
  Mac, and elsewhere when ffmpeg is installed) or a GIF. It's made out
  of sight, by a copy of ZigZag with no window that plays the lesson
  from its start on the design as it was then, so your window stays
  yours: the lesson's bar shows a progress bar, about how long is left
  and Cancel, and the status line says where the video was saved. (A
  lesson with a step such a copy doesn't do, your files or the agent,
  is recorded in the window itself as it's played again, as is any
  lesson where the GPU can't draw without a window; Esc stops that and
  keeps nothing.) The video doesn't show the whole window throughout:
  it moves in on a panel's controls as the teacher uses them, goes
  with the pointer where it has far to go, and is back out for a
  keyboard shortcut and at the end. The
  camera is unhurried: about a second to get anywhere, once for each
  trip of the pointer and not all the way along it, and still for work
  that's already in its frame. Each step's sentence is over the picture
  in large, heavy words, as the words over a phone video are, with the
  lesson's name at the top (and no bars for the steps: the apps a video
  is shared in put their own there). The lesson is played a little
  faster than it's taught, and faster still where it must be to keep
  the video near a minute (up to two and a half times; time spent
  waiting for the app is left out). Your own pointer isn't in it.
- A lesson's video is made in the shape it's to be shared in: as the
  window is, or for a phone, Square (1:1), Portrait (4:5) or Vertical
  (9:16, for a reel, a story or a short), saved 1080 pixels across. The
  one used last is marked in the Video… menu. A phone shape is set out
  for that shape, and for reading on a phone. The design is fitted to
  the frame, between the lesson's name and the step's words. The camera
  comes in on a panel until its labels are large enough to read there
  (about as large as 15-point words on the phone), and only a little on
  the design, so most of it stays in sight; when the pointer has
  further to go than the frame is wide, the frame goes with it. The
  step's words and the notes are sized for the frame and
  centred in it, and in a vertical video they keep clear of the top and
  the foot, where Instagram, TikTok and YouTube put their own buttons.
  The view is as it was once the video is done.
- A lesson reaches a command at the foot of a menu that's longer than
  the window has room for (Object › Simplify Design… in a window that
  isn't tall): the menu is scrolled to it.
- A lesson that clicks, points at or drags to a spot on the canvas
  that's out of view brings it into view itself (View › Zoom to Fit,
  said as it's done; drawn out further for a spot off the design too),
  where it used to stop with "outside the view", over and over at each
  Next. Both ends of a drag are in view before it begins.
- Deselect All in a lesson is shown as it's done with the pointer: a
  click on a bare part of the canvas, with no trip through the Edit
  menu. A stitch type the selection already has isn't chosen again from
  the Object menu or by its key: the step goes on without it. The
  teacher is told to show a thing the most direct way (the pointer on
  what's in view before a menu) and not to set what's so already.
- A lesson's video moves its camera only when there's reason to, and
  then all the way. It comes in on a panel's control where the teacher
  stays long enough for it to come in and rest (a note to read, a value
  typed, the words of the next step), not for a tool taken on the way
  to the design or a menu's title, and not for work on the design by
  itself. A menu is seen from its title to the row chosen in one frame.
  It never comes in by less than about a third, and changes how close
  it is only by a step worth making (1.4 times or more); it stays where
  it is while what's being done is well inside its frame, and a move
  too slight to matter isn't made. The video ends
  on a short, friendly line, as a good teacher would ("That's it!",
  "It's that easy.", "You've got this.", "Have fun with it!", "Happy
  stitching!"…): one of sixteen, a different one from video to video,
  in place of "That's the whole lesson."
- A lesson doesn't draw the keys it presses over the window or over
  its video: the step's words and the pointer say what's done.
- A lesson's video ends on the ZigZag wordmark sewn, with its sound: a
  little over two seconds after the last words, in Ocean, Berry or
  Retro thread, a different one from video to video. The lesson fades
  to the wordmark's dark ground first. In a video shaped for a phone
  the wordmark is a band across its middle. MP4 only: a GIF has no
  sound, and ends with the lesson.
- "Show me how…" goes to the teacher. Only a message with the word
  "teach" in it did: "can you show me how to design a zombie" went to
  the work agent, which gives no lessons and could only say it was
  handing over, and nothing happened. Now "show me how", "walk me
  through", "step by step", "a tutorial" and "a lesson" are all asking
  to be taught. And the work agent is told that the Teach me / Do it
  card is its only way to the teacher.
- A lesson starts sooner. An agent used to write the whole lesson
  before any of it was shown, and to write it all again when a step
  turned out wrong in rehearsal, which could be minutes with nothing on
  screen. Now it gives the first two or three steps, which start at
  once, and writes the rest while you watch those: the steps that come
  join the lesson, counted on as one, and the bar's count ends in a plus
  (2/3+) until the last have come. Each part is still rehearsed out of
  sight, behind the steps before it. And when a rehearsal finds a step
  that can't be shown, the steps before it are shown anyway, while the
  agent puts that one right.
- The teacher looks at what it draws. It used to work from coordinates
  alone and never saw the canvas, so a wheel put in the wrong place
  stayed there and the lesson went on. Now, when the steps it gives
  draw, move or resize something, their answer carries a small picture
  of the drawing as they leave it (from the rehearsal, so before you've
  seen them), with where each new or changed shape is, and the teacher
  puts right in the next steps what isn't where it belongs. Steps that
  draw nothing (a stitch type, a thread) are answered with words alone,
  as before, so those lessons are no slower. And a lesson that draws a
  thing out of several shapes (a truck, a face) is drafted first: all
  its steps are carried out out of sight, the teacher looks at the
  picture, corrects the steps once if a part is wrong, and then the
  lesson starts at once, as drafted.
- In Split, the side that isn't yours to work on can be looked around
  in. A two-finger scroll or a drag over the teacher's side pans it, a
  pinch or a mouse's wheel zooms it where the pointer is, and a double
  click fits its drawing to its half. (Nothing reached it before: it
  was as the teacher had left it, however close.) The lesson goes on
  from wherever you leave it.
- A lesson's video opens on a title card: what it's about to show, in
  large words on a plain dark ground ("Learn how to make a Santa
  ornament"). The words rise in, stay long enough to read, and rise
  away, and the lesson begins as the ground clears. The teacher writes
  the line with the lesson (`video_title` on the `teach` tool); a
  lesson without one opens on its title.
- A video leaves out the steps that had nothing to do when the lesson
  was shown: one whose every action was already so (a Deselect All with
  nothing selected, a stitch type the object had) used to hold its
  sentence on screen while nothing happened.
- "A step couldn't be shown, so no video was saved" no longer comes of
  a click that lands under something floating over the canvas. In a
  video of a shape of its own the drawing is fitted to a smaller frame,
  which could put its top under the Pen's options: a click there was
  refused, and the whole video with it. Now the canvas is slid from
  under whatever floats over the spot, as a hand would, in a lesson in
  the window too.
- A teacher that drafts a drawing and then gives the same steps again,
  where it could have said to show the draft, no longer has them
  rehearsed a second time: they start at once. And it's told more
  plainly not to write them out again.
- Lesson videos are shorter and quieter. They have the step's words
  and nothing else to read: no notes beside the controls (where a
  lesson had one, the pointer rests there a moment and the camera comes
  in instead), no command named as it's given, and no lesson name over
  every frame, now that the title card says it. A step's words are cut
  to their first clause. Steps that only say or point something out are
  left out, Deselect All is done without a trip to bare canvas, and the
  pauses between steps are shorter. The bar's speed is the video's too:
  at 2× the video plays no slower than that. **Quick Cuts** in the
  Video… menu (on to begin with) goes straight to each thing done: the
  pointer's trips across the window are cut to a dash, and drags are
  still shown whole.
- A video leaves out the teacher's own mistakes. When the teacher puts
  right something an earlier step drew wrong, it says which step
  (`fixes` on the step, with that step's actions as they should have
  been); the video shows the thing done right the first time and
  leaves the fix out. If the lesson can't be played that way, the video
  is made of the lesson as it was shown. The teacher is also asked to
  keep each step's sentence to a dozen words and to use notes sparingly.
- "…is under the lesson's bar" no longer stops a step. The bar makes
  way for a spot under it by going to the foot of the canvas, where it
  could cover the other end of a drag from corner to corner (and once
  there it never came back). Now it goes wherever leaves every spot
  clear, top or foot, and where neither does the view is drawn out
  until they all are.
- A video's words keep their place. They went to the top of the frame
  when the work was at its foot and back down the moment it wasn't, so
  in one step they could go up, down and up again. Now they move only
  from over what's being done, and stay where they went.
- The task bar under the selection is put away while the teacher has
  the canvas: with teaching mode on, and for as long as a lesson is
  open or its video is made (your own side of a Split keeps it). It
  floated over the work being shown, in videos too. Its setting isn't
  touched, so it's back as it was afterwards.
- A point the teacher can't reach as the view is no longer costs the
  closeness the lesson asked for, or the step. Zoomed in on the top of
  a drawing, a Pen click just out of view used to bring the whole
  design back into view, and could then land under the Pen's options
  and be refused. Now the canvas is slid until the point is in view and
  clear, and after any change of view the teacher looks again at what's
  over it.
- A lesson video has each step's words on a band across its top, the same height for the whole video. The words no longer move between the top and the foot, and nothing of the work is behind them: ZigZag is laid out under the band while the video is made. Each step's words fade in where the last were.
- Teaching mode is off when ZigZag starts. It used to be kept from the
  last time, so the Agent panel could open with the teacher answering
  when you meant to ask for a change.
- Next Step and Previous Step work at any point of a lesson, in the
  middle of a step too (they were greyed while the teacher worked).
  Next finishes the step being shown at once and shows the one after;
  Previous takes the step back to its start. From the start again works
  from the middle of a step as well.
- Every lesson starts on the design itself. Split is for the lesson
  it's pressed in, and is no longer how the next one starts.
- Turning Split off no longer clears the canvas of what the teacher
  drew. If you haven't changed your own side, the teacher's work comes
  over to your design (one change, yours to undo), with what it had
  selected and the tool it held, and the lesson goes on from there,
  back a step included. If you have worked on your own side, that's
  what stays, as before.
- Fewer warnings in the Agent panel during a lesson. A step that
  couldn't be shown is a quiet line saying which step and why, where the
  whole of what the agent was told (every control on screen, by name)
  used to be shown as a warning. An agent that asks about the design
  while a lesson is playing is told so at once, where its call used to
  go unanswered ("the studio didn't answer in time"). And the check
  for problems a turn left in the design isn't run on what a lesson
  drew: the Issues list has them. Deselect All with nothing selected no
  longer stops a lesson.
- A fill with an end point is sewn toward it. Its rows were sewn away
  from the start point, wherever the end point was, and then a straight
  line of stitches ran from the last row back across the finished fill to
  the end point. Now the rows finish at the end point. With the start
  and end side by side, the needle goes in at the start, runs to the far
  side under the rows still to come, and sews back to the end. With the
  end point partway along the fill, the rows on each side of it are sewn
  toward it, one half and then the other, the thread taken between them
  under the half still to come. The fill's sections are put in the order
  that keeps travel off rows already sewn and finishes on the end point,
  and a start point that can only be reached across the open cloth (the
  tip of a C, ending on the same arm) counts as a cut in that choice. A
  start point is reached round the inside of the outline where a straight
  way to the first row would leave the shape, instead of being passed
  over. A fill with neither point is sewn as before.
- A shorter Stitch panel bottom. Underlay is one menu (Automatic, or
  its passes) at any width. The Sewing, Trim and Connect rows are one:
  a Start menu (where sewing starts, Trim Before, As Planned) and an End
  menu (where it ends, Trim After, Jump to Next, Run to Next, Stop, As
  Planned, a dashed ring), with the Layers list's marks for each, and beside each name
  the marks of what's set, lit as the Layers bar lights them.
- A dock's « / » is gone from its first panel's header. Collapse to
  Icons is in each docked panel's ☰ menu (Expand Panels, from a panel
  flown out of the strip) and, for the panels on the right, in the
  Window menu. The toolbar's sidebar buttons switch their dock between
  its panels and the strip of their icons, where they hid it; the Window
  menu's Left Dock and Panels still hide it outright.
- Fill rows in arcs, chevrons and waves. Under Fill Angle in the Stitch
  panel, a row of icons lays a fill's direction line for you: none
  (straight rows), down the middle of the shape (Follow Shape), or from
  side to side as an arc of a circle, a peak or a wave. A second click
  turns the line over, and the icon of the shape laid is lit. The arc
  goes as far round as the fill's rows still follow it, up to half a
  circle. Each is an ordinary line afterwards, for the Fill Angle tool
  and the path tools. In the Compact layout the icons are with the
  advanced settings, until a fill has a line. Setting the angle (in
  the panel, or by dragging across the fill with the Fill Angle tool) no
  longer drops a fill's line: an arc, peak or wave is laid again at the
  new angle, the same way up, and any other line turns with it about
  its middle (for agents too). Dragging the middle of a straight Fill Angle line
  now bends it into an arc of a circle, its ends curving into it, where
  it made a dome with points at its ends; a smooth point of a line
  dragged with that tool bends the line through it as the Curvature tool
  does, and a Peak's point stays a point. Agents lay the same lines with
  `direction_mm` `"arc"`, `"peak"` or `"wave"`. Thanks to André Monteiro
  for the Arc this is built on
  ([#67](https://github.com/simpsoka/zigzag/pull/67)).
- Stitches follow an edit sooner in a design of like colors. Moving a
  point of a connection in a traced design of some 130 greens left the
  thread where it had been for most of a second before it went to the
  new line, and so did every other edit there. Nearly all of that was
  one search: for a way to sew from one object to the next across thread
  of a like color (the document's Blend), which asks what lies under
  each of some hundred thousand points, and read every edge of every
  object for each. An object's edges are now sorted by height once, and
  a point is asked of the few that pass it. A fill's area as its rows
  cover it is kept from one plan to the next as well. The stitches are
  the same to the last one. That design is planned again in 53 ms where
  it took 620, and opens in 0.2 s where it took 0.75.
- Stitches follow an edit sooner in a design with lettering in it. The
  order a letter's satin columns are sewn in is searched for (the one
  with fewest cuts), and it was searched for again every time the design
  was planned, whatever had changed: in a design with a line of type of
  38 columns, over 0.7 s of the 0.83 s each edit took. What the search finds
  for a letter is now kept from one plan to the next, by everything the
  search reads (the letter's columns, where the thread comes to it, the
  columns sewn before, the steps found cut when an order was tried out),
  and used again while the object sewn next is still reached from the
  same places. And the search itself, when the lettering has changed and
  it has to be made, takes the same steps in under half the time: its
  tables are looked up with a quicker hash, the ways to go on from each
  place are sorted by distance once and not at every step, and what a
  step works out for all of them it works out once. The stitches are the
  same to the last one. That design is planned again in 0.06 s where it
  took 0.83, and from nothing in 0.46 s where it took 1.0.
- And sooner again, in any design. The ground a connecting thread can
  hide under (the object it's going to, and what's sewn over it later)
  is kept from one plan to the next, and finding it again meant reading
  every coordinate of every object it's made of, at each gap between
  pieces. An object's area is now fingerprinted once a plan, and a
  satin's columns once for as long as they're kept. That takes a tenth
  to a fifth off each plan after an edit in the designs timed (88 ms to
  71, 54 to 42). The stitches are the same to the last one.
- Edit Stitches works on an appliqué. Object › Edit Stitches wasn't
  offered for one, and a double-click on it only left a line in the
  status bar: an appliqué is sewn in three steps with two machine stops
  between them, and edited stitches had nowhere to keep a stop. They
  do now. Its needle points are edited like a fill's or a satin's: the
  satin cover is what's shown, the Underlay box brings in the placement
  line and the tack-down, and however the points are moved, added or
  taken out the machine still stops to have the fabric laid on and
  trimmed. Saved with the object as before (a run sewn after a stop
  begins with `stop`); a design saved this way and opened in 0.1.17
  sews the appliqué from its shape and settings instead. Agents'
  `get_stitches` marks such a run `after_stop`, and `edit_stitches`
  keeps the stops. Tartan and satins in several colors are still not
  edited point by point.
- Dialogs can be moved. A tool's dialog (Round Corners, Simplify,
  Rotate, the Distort & Transform effects) opens over the design it
  changes as you type, with no way to see what it did: drag it by its
  heading, or anywhere on it that isn't a control, and it goes where
  it's put. Offset Path, Clean Up, Add Text, Test Swatches and a
  shape's size window are dragged by their title bars. So is every
  other dialog (Settings, Cloud Designs, Contact Support, the
  questions). A dialog stays inside the window and opens where it was
  left until ZigZag is quit.
- Help › Contact Support: a long message scrolls in its box, with a
  scroll bar, instead of growing the window until Send and Cancel were
  off the bottom of it and the message had to be cut down to send it.
- An agent can say how to do a thing by hand, not only do it. Asked "how
  do I add direction lines to a satin?" or "where is that setting?", it
  looks the window up with a new tool, `gui_guide`: every tool in the
  tool strip with its key and steps, every menu command with its path
  and shortcut, what each panel holds, the Stitch panel row each
  `set_object` setting is in, and what each of the agent's own tools is
  in the window. The keys are those of the system ZigZag is running on,
  and where the window is in another language each name comes as the
  person sees it too. It's made from the tools glossary and the menus
  themselves, so it can't fall behind them.
- The README said the Fill Angle tool's key was A in one place: it's G
  (A is Direct Selection). It now also says how a satin's rungs are
  drawn and edited: the Satin Column tool (Shift+P), Object › Break into
  Columns, and Direct Selection afterwards.
- Every space typed into lettering is kept: several in a row, and at
  the start or end of a line, each as wide as a space and each with its
  own place for the caret. They were drawn as one, and dropped at a
  text's ends, so a second space did nothing but leave the caret where
  it was. Spaces at the end of a centered or right-aligned line don't
  move its letters. Text from before is read as it was drawn (one space
  where several were typed) and stays that way, whatever else about it
  is changed, until more spaces are typed. A tab pasted in is a space,
  with its own caret, and a carriage return is a line's end. Thanks to
  Ansuman Samal for the fix this is built on
  ([#54](https://github.com/simpsoka/zigzag/pull/54)).
- Realistic thread: close up, each stitch is drawn as yarn, with its
  twist, a crown that catches the light and a rounded end where it goes
  into the fabric, and satin as a fuller, smoother strand. A long satin
  stitch stays bright between its ends, and black or another dark thread
  keeps a faint sheen, so its stitches can be told apart. Further out
  the detail fades to shading, so a fill doesn't turn into a pattern of
  its own. It's on by default; View › Realistic Thread, or the checkbox
  in View Options at the top right, switches back to the plain look,
  which can be easier to read stitch by stitch. Only where the GPU draws
  the stitches: the CPU, the Sew screen among them, draws them plainly as
  before, and so does a computer whose graphics can't build the
  realistic look, rather than losing the GPU altogether. It costs about
  what the plain look does. Thanks to wesleydanieell for the realistic
  thread
  ([#72](https://github.com/simpsoka/zigzag/pull/72)).
- The Curvature tool's curve no longer swings out the wrong way. After a
  short step, a point placed a long way back past where the step began
  sent the curve off away from it and round in a wide loop: it followed
  the circle through the three points, which there goes more than half
  way round. Now it bends toward the middle of the turn instead, easing
  into that as the turn grows, so a point being dragged doesn't jump.
  Thanks to wesleydanieell for the fix this is built on
  ([#73](https://github.com/simpsoka/zigzag/pull/73)).
- The Shape Builder and Pathfinder no longer stall on shapes nearly on
  top of each other. The slivers between their edges were kept until the
  end and cut again by every shape after, so two dozen circles 2 mm
  apart took half a minute, and a dozen closer ones two minutes, with
  the window not answering. They take a few hundredths of a second now,
  and 400 a few seconds. The parts found are the same, except that two
  a hairline had joined are now two parts, and a small part beside such
  a hairline is no longer lost.
- Pathfinder › Divide and the Shape Builder keep fine details. A thin
  line or a dot (under a square millimetre, or thinner than a fifth of
  one), drawn by itself or as one part of a bigger shape, was taken for
  a sliver left between two shapes' edges, wherever it lay. Divide
  dropped it, and cut a slot where it had been in the shape under it;
  the Shape Builder couldn't pick it out, so a drag over every part
  left a shape's details behind as an object of their own. A detail is
  now a part like the rest, where it's seen: whole across the edges of
  the shapes it lies on, which stay whole under it, and less what a
  shape in front covers.
- Running stitch round a curve no longer comes out in stitches a tenth
  of a millimetre long. The walk round the inside of a fill's edge, the
  thread's way round that edge from one part of a fill to the next,
  running-stitch outlines, contour fills and an appliqué's placement
  line all put a stitch at every point of the outline they followed. An
  outline drawn in many short curves (traced art, a small shape scaled
  up, a hole another shape cuts in a fill) has points 0.1 to 0.5 mm
  apart, and that many tiny stitches one after another fray the thread
  at the needle until it breaks: a Brother Skitch stopped with "upper
  thread" at the same place in one design time after time, with two
  makes of thread, and from Artspira too. Stitches are now the length
  set, the same from one corner to the next, and shorter only round a
  curve, so that none passes more than 0.1 mm from the line; corners are
  still sewn exactly. In that design the stitches under 0.15 mm went
  from 88 to 4, and its first hundred stitches from 0.39 mm on average
  to 1.39 mm. Of 26 designs tried, 17 had such a stretch somewhere
  before and 7 do now, each in a shape that small itself (the point of
  a crescent, a squiggle in a traced line, stitches of an imported
  file). Designs from before come out with fewer stitches, and look
  the same.
- The checks find what's left of them: "Tiny stitches one after
  another", a warning, where ten or more stitches in a row average
  under 0.3 mm, with the object and the place. Raising Min stitch to
  0.3 mm joins them into longer ones, and an agent reviewing a design
  is told to do that.
- Less work per frame in a design of many objects. Reading every
  object's outline (for snapping, the lasso, Clean Up) walks the drawing
  once, not once for each object. A point being dragged gathers the
  points of its path it can snap to at the start of the drag, not at
  every move. The Direct Selection pointer passing over the canvas
  looks only for a point of the picked path under it, not along the
  path's segments and through every object. And a click on a straight
  segment is found by where it falls on the line, without walking it
  as a curve.
- Windows and Linux: a menu taller than the window scrolls. The Object
  menu is longer than a small or unmaximized window is high: it opened
  up over the menu bar with its last commands (Simplify Design, Test
  Swatches) past the window's edge, where nothing could reach them. A
  menu now opens under its title in the room there is, with a thin
  scroll bar when there's more below, and the wheel or a drag of the
  bar brings the rest in. Submenus do the same. A menu that fits is as
  it was. Thanks to Tyeth Gundry, who found it and wrote the scrolling
  ([#66](https://github.com/simpsoka/zigzag/pull/66)).
- New "Underlay inset" setting per object (Advanced mode; `underlay_inset_mm` in the agent tools):
  how far inside the edge a satin's contour and zigzag underlay, or a fill's
  edge walk and underlay rows, run, 0 to 3 mm. Unset sews as before.
- A thread route drawn by hand (`route_mm`) turns, moves and scales with
  the design when the whole design is moved, turned or scaled, instead of
  staying where it was. (An object moved alone still keeps its route.)
- The agent sets where an object starts and ends in mm (`set_object`'s
  `start_mm` and `end_mm`) and reads them back in `get_design`. Thanks to artapo
  ([#69](https://github.com/simpsoka/zigzag/pull/69)).

- The Scissors and the Eraser, in the Shape Builder's flyout beside the
  Knife. **Scissors**: click a line to cut it in two (the second piece is
  sewn straight after the first), or a closed outline to open it there.
  It has no key of its own: C is Contour Fill. **Eraser** (Shift+E):
  fills lose the area under it, as one object if they hold together or a
  piece each if it parts them, and lines are cut where it passes;
  Alt-drag rubs out a box, and [ and ] size it. A piece cut off takes
  neither stitches edited by hand nor a thread route drawn to the object.
- A connection can be re-routed from the middle of a stretch. The
  selected object's connection shows a small ring at the middle of each
  straight stretch, with the Selection and Direct Selection tools;
  dragged, it pulls a new turn out from right there.
- A thread route drawn by hand is checked against what it lies on now.
  Where 2 mm or more of it stands out, the object is noted in the
  checks, with how much is on bare cloth, and an agent setting a route
  is told. Such a route may also be joined to the thread where it comes
  nearest, instead of straight to its first and last points across
  whatever lies between, when that shows at least 1 mm less: on 27 real
  designs, drawn routes showed 96 mm where they had shown 133.
- Share panel: while this computer has shared nothing, **See an
  example** beside "Not shared yet." opens an example share page.
- The Agent panel's offer of this design's last chat is its title,
  underlined as a link and cut to one line, with how long ago after it.
- A comment pin left with nothing in it goes once it's no longer being
  written, as Escape already did, instead of staying as an empty
  "Add a comment…" row.
- A lesson's notes keep out of the way: a note left up after a step goes
  once you press a button or key of your own, keeps off what's selected
  on the canvas, and fades almost away under your pointer. The lesson
  bar stays still while its Video menu is open.
- A command a lesson runs by its keys acts on the lesson's copy, never
  your own file (a ⌘S step beside your design would have saved over
  it). Ending a lesson stops a video still being made and puts the view
  back.
- The Shape Builder and Pathfinder divide a big scattered selection at
  once: a thousand circles standing apart took 5.6 s, now 41 ms.
- Plans from scratch take about 7% less time, with the same stitches to
  the last one: the zones travel hides in are built a row at a time.

## 0.1.17 — 2026-12-02

- A stroke set to Satin that's wider than 8 mm is sewn in rows that turn
  with it, each row across broken into stitches as long as a fill's,
  their needle points staggered. It was filled flat at one angle, which
  lost the look of satin as the stroke bent. A shape that isn't one
  stroke (a disc, a T) is still filled, and says so
  ([#58](https://github.com/simpsoka/zigzag/issues/58)).
- Object › Path › Narrow to Satin Width draws such a stroke in to what
  one satin stitch sews, where it's wider, and leaves the rest of it
  alone. The note on a satin sewn in rows has a button for it.
- A fill's rows can follow a line: along a leaf, round a bend, in
  waves. With the Fill Angle tool, drag across the fill for an angle as
  before; its line has a point at each end and one in its middle. Drag
  an end to turn it, the middle to bend it, and click the line for more
  points. Double-clicking a selected fill's direction line with the
  Selection tool takes the tool up. The line is a path: Direct
  Selection, Add and Delete Anchor Point and the Anchor Point tool edit
  it too while its fill is selected. It's saved with the fill and moves,
  turns and scales with it.
- Follow Shape, under Angle in the Stitch panel, lays that line down the
  middle of the shape, so its rows run the way the shape does. A shape
  with no bends to follow (a square, a rectangle, a disc, an oval) is
  sewn straight instead, along its long side. Sew Straight takes the
  line away again.
- The connection the thread arrives by is a path of the object it leads
  to. It lights up under the pointer as before: click it, and its object
  is selected with the connection shown. With the Selection tool, drag
  one of its points, or a stretch of it for a new point, and
  double-click a point to take it out. With Direct Selection or the
  Pen's tools it's edited like any path: pull handles out of a point
  for a curve. Its two ends stay where the thread leaves one object and
  begins the next.
- The two are told apart on the canvas: a fill's direction line is
  yellow, with a bigger arrowhead, and a connection is green (cuts are
  red). Both have a dark edge, to show on any thread colour. With Direct
  Selection, they're out of the way while points of the outline are
  picked, and back when the points are let go of. View › Editable Stitch
  Direction and View › Editable Connections turn off taking hold of them
  with the pointer at all, for working on shapes that lie under them:
  they're still drawn, the Fill Angle tool still edits the line, and
  the panels and menus still change both. The two switches are
  remembered. Neither is drawn in the Shapes view, which is the shapes
  alone (the Fill Angle tool shows its line there too).
- Edit › Paste in Place (⌘⇧V) puts a copy exactly where the original
  is, and Paste in Front (⌘F) and Paste in Back (⌘B) do the same
  sewn just after or just before what's selected (with nothing selected,
  last or first): an outline over a shape, the layers of an appliqué.
  Paste and Duplicate still step the copy aside.
- The Satin Column tool (Shift+P, with the Pen): draw a satin as a
  ladder. Click one edge of the column, then the other, and go on down it
  pair by pair; each pair is a rung, the line a stitch lies along, so the
  way the stitches lean is set as you draw. The clicks are those of the
  program you're likely to know. On Windows and Linux, Wilcom's and
  Hatch's: a click is a corner point and a right-click (or Alt-click) a
  curve point. On a Mac, Embrilliance's: a click is a curve point,
  Alt-click or Control-click a corner, and a right-click ends the column.
  Either edge can be clicked first.
  Enter ends it: one satin object, whose rails and rungs Direct Selection
  reshapes afterwards.
- The Curvature tool edits a path that's already drawn, whatever drew it,
  with no handles to pull: drag a point and only the curve at it moves,
  double-click it (or Alt-click) to turn it between smooth and corner,
  click the outline to add a point, Backspace to take the picked one out.
  Click an end of an open path and the next clicks go on from it; a click
  on its other end closes it. Smooth points are drawn round and corners
  square.
- Object › Distort & Transform: Free Distort, Pucker & Bloat, Roughen,
  Transform, Tweak, Twist and Zig Zag, as in Illustrator. Each previews
  as you set it, and stays with the shape: choose it again to change its
  settings, or Remove Effect to get the shape you drew back. Moving,
  turning and scaling keep the effect; editing the shape's points makes
  it the shape. With several shapes selected, Distort together treats
  them as one. Text is distorted once it's outlines (Type › Create
  Outlines).
- File › Open from Cloud… lists your designs, and not the pages you've
  shared. File › Share… keeps a copy of the design online for its page,
  and that copy was listed beside the design under the same name, as if
  the design had been saved twice. A page is still changed and taken down
  from File › Share…, with its design open.
- While an update is checked, the toolbar's button says Checking…. After
  a quick download it stayed at "Downloading 0%", or wherever it had got
  to when ZigZag last looked, until the update was ready.
- For VoiceOver and other assistive tools, what's under the pointer on an
  open menu is the menu's row. It was whatever the menu covered, and a
  tool that pressed it pressed that: a row of the toolbar's Update menu
  switched the panel underneath to Layers. Every menu and list of choices
  is put right; clicks of the mouse were never affected.
- Any object's stitches can be edited one needle point at a time. Object
  › Edit Stitches, or a double-click on the object with the Selection
  or Direct Selection tool, dims the rest of the design and shows its
  needle points (a breadcrumb says where you are, as in a group): drag
  one to move it,
  arrows nudge the picked ones and Backspace takes them out, the Add
  and Delete Anchor Point tools put one on the thread or take one away,
  and the Lasso picks many. Esc, Done or a double-click off the object
  comes back out, as out of a group. What's shown is
  the stitching on top, the rows of a fill or the stitches across a
  satin; the underlay beneath it and the thread carried under the object
  from one part to the next stay as they are, out of the way, until the
  bar's Underlay box is ticked, which brings them in (fainter) to edit
  as well. The object stays
  what it was, a fill or a satin with its shape and settings, and is
  sewn as you left it: its stitches are saved with it in the SVG, move,
  turn and scale with it, and nothing done to the rest of the design
  changes them. In Layers its stitch type's picture becomes a blue
  Edited mark. As in other digitizing programs, the edits are to the
  stitches as they stand: change the object's outline or one of its
  stitch settings and its stitches are made again (the status line
  says so, and Undo brings the edits back). Object › Discard Stitch
  Edits does that on purpose. Its thread, its place in the order, and
  trims and stops round it can change freely. Text, appliqué, tartan
  and objects sewn in several threads aren't edited this way; stitches
  from a machine file are edited as before.
- Agents have this release's tools too: `set_object`'s `direction_mm`
  lays a fill's direction line (your points, or "follow" for the middle
  of the shape) and `get_design` gives it back; `narrow_to_satin` is
  Narrow to Satin Width; `duplicate_objects` takes `order` front or back
  (Paste in Front and in Back); `distort` puts on, changes and takes off
  the seven Distort & Transform effects, which `get_design` lists as
  `effect`; and `get_stitches` and `edit_stitches` read an object's
  needle points (the stitching on top, or with its underlay) and move,
  add, take out or discard them.
- The Skitch window calls the machine "Skitch". It showed the model the
  machine reports, which is Brother's product code ("888R0050201") and
  read as an error code beside "Paused" or over a thread error. The code
  is still under Machine details.
- Starting a thread on the Skitch, the window says to hold the thread's
  end lightly, stop after 5 or 6 stitches, trim it and start again, as
  Brother's manual does: a loose end isn't always caught, and the machine
  then stops for a thread that came out.
- On the Skitch the thread is no longer cut for a hop of 5 mm or less.
  It's carried across, tied at both ends, for snipping afterwards, as
  Artspira does: it cuts long jumps only. Every cut is a fresh start the
  machine can miss, and lettering had many (13 of 24 in one two-line
  test). Longer hops are cut as before; other machines' files don't
  change.
- On Linux, ZigZag no longer looks frozen while Open, Place, Import
  Reference Image, Save As or Export has the desktop's file dialog
  open. The window went without drawing or answering until the dialog
  closed, and a click on it put the dialog behind it, out of sight. The
  window keeps drawing now, the dialog stays in front of it, and Esc in
  ZigZag's window gives up on a dialog that never appears
  ([#61](https://github.com/simpsoka/zigzag/issues/61)).
- Closing a tab you've just opened goes back to the tab you were in. It
  went to the next tab along, a different design each time. Once you've
  looked at another tab, closing goes to the one on the right, as
  before.
- With more tabs open than fit across the window, a click on a tab
  leaves the tabs where they are, and a tab dragged along them lands
  where it's dropped. The tabs slid along under the pointer at each
  click, so the one clicked jumped to the far end, and a dragged tab
  could land several places from where it was let go.
- The Skitch window's Machine details no longer has Settings bytes, a
  section for working out the machine's settings that read as part of
  the app.

[Full release notes](packaging/releases/0.1.17.md)
· [Downloads](https://github.com/simpsoka/zigzag/releases/tag/v0.1.17)

## 0.1.16 — 2026-12-01

- A Shapes view, beside Thread and Stitch Lines in the status bar (and
  View › Shapes), for designing: each object is a flat shape in its
  thread color, on your fabric. An edit shows at once, however long its
  stitches take, and they're updated once you pause; an export, the
  Skitch window or an agent doesn't wait for the pause. It doesn't show
  what only stitches do, so check Thread before you sew. Thread is still
  what ZigZag opens in.
- File › Import Reference Image… puts a picture under the stitches to
  trace over: in the middle of the hoop, locked and dimmed, and never
  sewn. Its row in Layers sets its opacity, hides it or unlocks it, and
  pictures embedded in an SVG are shown the same way. Images stay in
  your file, and are left out of shares and cloud uploads. Thanks to
  wesleydanieell ([#60](https://github.com/simpsoka/zigzag/pull/60)).
- The Type on a Path tool, with Type in the tool strip: click a path, or
  a shape's edge, and type. Brackets at the text's start and end set
  where on the path it begins and ends, and the one in the middle slides
  it along or flips it. The Type tool puts text along an open line you
  click. Deleting the text deletes its path too. It replaces Arc Over
  and Arc Under; text on an arc stays as it is.
- Kern, in the Lettering panel, goes by the cursor: click between two
  letters to set the space between them, or select several. The panel no
  longer has Scale or Case: stretched text has its Width there, with
  Reset, and Type › Change Case sets its case.
- With several objects selected, a change in the Stitch panel applies to
  all of them with the same stitch type, and so does the Angle tool. A
  setting they don't share shows a question mark, and whatever you set
  it to is for all of them. With different stitch types selected, a
  Multiple tile takes the place of settings they don't share. Thanks to
  rem-code-s for the report
  ([#56](https://github.com/simpsoka/zigzag/issues/56)).
- Click an object's stitch type in Layers or Sequence to pick another
  from a small bar.
- Panels fit themselves to their dock as you make it narrower: each
  setting stays on one line, lengths leave off their unit, and narrower
  still, numbers and menus are underlined text to click. In the Compact
  layout, or a narrow panel, a row of Layers or Sequence keeps its eye,
  lock and stitch type in a menu, so its name has the room. More, at the
  bottom of the Stitch and Document panels, opens the settings they
  leave out, and stays as you leave it.
- Preview a design on fabric: click the swatch next to Preview on's
  color in the Document panel for a library of 17 fabrics, tinted with
  that color. It's saved with the design and never changes the stitches.
- Four more fabrics to sew on: Light woven, Performance knit, Towel and
  high pile, and Leather and vinyl, each with its own density, stitch
  length, pull compensation and underlay.
- A fill's underlay can be picked, as a satin's can: an edge walk, rows,
  both or neither. Automatic is what the fabric needs, as before.
- A shape set to Satin that's too wide to be one (over 8 mm) is still
  filled, but now says so, in the Stitch panel, on its row in Layers and
  in Issues. A narrow fill is said to look cleaner as satin only where
  it would.
- A connection clicked on the canvas stays in hand while you use the
  panels, and both the objects it goes between are marked in Layers and
  Sequence. Turning off Run to Next takes a route drawn on the canvas
  with it. After the last object in a thread there's no longer a cut or
  a stop to set.
- The Agent panel's agent no longer goes round and round on a problem it
  can't fix: one that outlasts its fixes it's told to leave, and to say
  so. Its turn has a time limit (asked to finish at 5 minutes, to wrap
  up at 10, stopped 5 minutes later), with Keep Going for 10 minutes
  more. Its changes are kept.
- AI features can be turned off, in Settings › General or the Agent
  panel's menu: the panel, its commands, comments on the canvas, Fix and
  the server agents connect to all go, and come back as they were.
- Faster: opening a big design, or one with lettering, shows the artwork
  at once and the stitches when they're ready; a design of many traced
  shapes set to Satin that took over a minute to plan takes a few
  seconds, with the same stitches; and zoomed in, jump lines and
  outlines are only drawn where they show.
- Saving a design replaces the file only once the new one is whole on
  disk: a crash, a full disk or a drive pulled part-way left the design
  cut short. Settings, machines, palettes and the panel layout are
  written the same way. Unsaved changes made just before Simplify, Round
  Corners or Rotate was opened are kept through a quit.
- Updates are only installed if they're signed with a Developer ID that
  Apple issued to ZigZag's developer, and a download that stops arriving
  is given up and tried again later.
- Connecting to the Skitch always comes to an end: after about 40
  seconds without an answer its window says why, with Try Again, and one
  that stops answering is taken as lost after 10 seconds. The status bar
  says less of a Skitch that's at rest.
- A satin shape or letter is cut into the same columns every time: they
  could depend on what had been planned before it, so a design could sew
  a little differently in the studio than from a freshly opened file.
  Some are now cut a little differently than in 0.1.15, and sew as
  cleanly as before.
- An SVG that begins with a `<!DOCTYPE>` line opens, as Illustrator's
  Save As SVG and older Inkscape write.
- Fixes: Offset Path and Outline Stroke on several objects keep each
  one's thread and settings; Delete from a layer's right-click menu no
  longer closes ZigZag; the Transform panel's Rotate turns the selection
  once; selecting an object no longer resizes or moves it; a palette's
  new name is kept; Undo still goes back one step after Smooth, Path
  Eraser, Join or Clean Up can't change a path; a design exported from a
  share link ties off before a jump left uncut; a text's rows no longer
  answer for each other when Layers and Sequence both show (thanks to
  wesleydanieell, [#59](https://github.com/simpsoka/zigzag/pull/59));
  and design files with absurd sizes in their settings can't hang ZigZag.

[Full release notes](packaging/releases/0.1.16.md)
· [Downloads](https://github.com/simpsoka/zigzag/releases/tag/v0.1.16)

## 0.1.15 — 2026-11-29

- A Sequence panel beside Layers lists the design as it sews: a bar for
  each color block, in the machine's order, with its objects under it.
  Drag a row or a whole block to sew it somewhere else. It opens in front
  of Layers in a new layout. Thanks to wesleydanieell for the idea and
  the feedback on it
  ([#49](https://github.com/simpsoka/zigzag/issues/49)).
- Each row says what the thread does after its object, and lets you say
  it: Trim, Jump (carried to the next object uncut, to snip by hand), Run
  (sewn on to the next) or Stop, as the connectors of Wilcom and Hatch.
  What you set shows in blue; what ZigZag decides (a cut, a connection, a
  thread change) shows in gray for the row you point at or select, or for
  every row with the panel menu's Always Show Trims. Pointing at one
  shows it on the canvas: a red point for a cut, the yellow line for a
  connection. The same settings are in the Stitch panel, under Trim and
  Connect, and Layers rows have them too.
- A text's row opens to its letters, in the order sewn, each with the
  same place for the thread after it: cut between two letters, or run or
  jump from one to the next, and the text stays editable.
- Fills can fade: the rows open up across the shape until what's sewn
  under it shows through, for soft shading in thread. The agent shades
  with faded fills when asked.
- The stitch-out bar shows the design's stops in their thread colors;
  hover one for its thread or a break for the change there, and step from
  stop to stop with the arrows, View › Previous Stop / Next Stop, or `,`
  and `.`. It opens up while it plays. Thanks to MarcoDjallo for the idea
  ([#51](https://github.com/simpsoka/zigzag/issues/51)).
- Updates download in the background and wait for Relaunch to Update.
  The new copy is checked before it replaces the old one, which is kept
  so you can go back; Help › What's New shows what changed.
- Opens and places Coloreel CSE files, in the colors their threads are
  given. A gradient or stripes along a thread, which only a Coloreel unit
  can sew, comes in as one flat color.
- Direct Selection: Shift-click picks several objects, and a drag moves
  them together.
- Open from Cloud opens on what's kept on this computer, sorts, shows a
  list or pictures, and goes to the tab a design is already open in.
- Send to Machine names the machine that wasn't found and lets you change
  it from there; the Wi-Fi search says how many it found.
- Threads lists each thread once. Connect and Blend are in Object ›
  Simplify Design. A hidden color block keeps its place in the Sequence,
  its name struck through, and its thread leaves the Threads list.
- Faster where it was felt most (measured on a Mac, on a traced logo of
  16,000 stitches; the stitches themselves are unchanged):
  - Typing on the canvas: a keystroke takes about 10 ms where it took
    about 29, nearly 3× faster.
  - Changing a text's font: the switch is about 5× faster (1 to 2 ms
    from 8) and the frame after it about 6× (2 to 3 ms from 15 to 20).
  - The first shape drawn in a design with no text no longer waits for
    every font on the computer to be read: under 10 ms, where it could
    stall for a second.
- Typing a space into text on the canvas no longer starts the stitch-out
  playing, and text of only spaces no longer makes the object vanish.
  Thanks to Ansuman Samal for the fix
  ([#53](https://github.com/simpsoka/zigzag/pull/53)) and Ron Nabuurs for
  the report ([#52](https://github.com/simpsoka/zigzag/issues/52)).
- Machine files: a JEF file cuts the thread before a short move where it
  used to carry it across, and a PES or PEC file no longer marks every
  move as a trim.
- Agents: a batch takes up to 256 steps, and one step can change any
  number of objects; a cut, stop or connection an agent sets shows in
  gray, as ZigZag's own do, and leaves the sewing order as it was.
- Fixes: the trace window stays on screen and can be moved; the Issues
  list shows all of itself; recovery files are written off the window's
  thread, so saving them no longer holds up a frame; Clean Up leaves live
  lettering alone; VP3 files' trims are read as trims; and several rare
  crashes on malformed files and settings are gone.

[Full release notes](packaging/releases/0.1.15.md)
· [Downloads](https://github.com/simpsoka/zigzag/releases/tag/v0.1.15)

## 0.1.14 — 2026-11-28

- macOS: menu commands and keyboard shortcuts keep working after changing
  the interface language in Settings › General › Language.

[Full release notes](packaging/releases/0.1.14.md)
· [Downloads](https://github.com/simpsoka/zigzag/releases/tag/v0.1.14)

## 0.1.13 — 2026-11-28

- Send to Machine: Brother and Baby Lock machines with Wireless LAN
  (SE700, SE2000, PE900, Innov-is and others) take a design over your
  network, and ones plugged in by their USB cable take it as a drive.
  The window finds the machine, checks the design fits its field and
  memory, sends it in the machine's format and says where it is on the
  machine. Machines connected to before are remembered, and one can be
  added by its address in Settings › Machines. Not yet tried with a
  real machine.
- 59 more machines (Brother, Baby Lock, BERNINA, bernette, Janome, Elna,
  Husqvarna Viking, PFAFF, Singer, Melco, Tajima, Ricoma), chosen by
  brand. Settings › Machines lists your machines: add one with +, rename
  it by clicking its name, and tick one as the default ZigZag starts on.
- The machine is the app's, not each file's: choosing one sets every
  open design up for it, and a file is set up for it as it opens.
- Cloud designs: File › Save to Cloud keeps a design in your zigzag.diy
  account and File › Open from Cloud… opens it on any computer signed
  in. A design changed in both places asks which to keep, and the other
  is kept beside it.
- ZigZag in eleven more languages: German, French, Spanish, Italian,
  Brazilian Portuguese, Dutch, Polish, Turkish, Japanese, Simplified
  Chinese and Korean, in Settings › General › Language and the Windows
  installer. Lengths can be typed with a decimal comma.
- A Compact layout (Settings › General › Layout) with slimmer bars and
  narrower panels, and two-finger pan and pinch on touch screens.
- Stitch panel: the stitch types sit in one row with the rest behind
  "…", can be dragged into your own order, and the one in use, clicked
  again, turns stitching off.
- Thread charts: Madeira Polyneon joins Brother and Janome (425
  threads). Charts run as a rainbow or by number, each maker's whole
  chart is a palette, and a thread keeps the name of the chart it's
  from whichever chart is showing.
- Lettering in a font another computer hasn't got is set there in one
  like it (serif, sans, script or monospace), and Share says which
  fonts only this computer has.
- A saved design's canvas is the size of its hoop, so it opens whole in
  other apps.
- macOS: files opened from the Finder (double-click, Open With, the
  Dock) open as tabs.
- An EXP is exported with BERNINA's `.inf` thread colors beside it.
- Settings › General › Renderer chooses what draws the window (Metal,
  DirectX or Vulkan, or OpenGL); if one can't start, ZigZag starts
  again with the other.
- Help › Getting Started and Tools Glossary open the guides on
  zigzag.diy.
- File › Send to Skitch… is now Send to Machine…; agents have
  `send_to_machine` (with `host` or `drive`), and the command line has
  `zigzag wlan find | info | send` and `zigzag usb list | send`.

[Full release notes](packaging/releases/0.1.13.md)
· [Downloads](https://github.com/simpsoka/zigzag/releases/tag/v0.1.13)

## 0.1.12 — 2026-11-25

- A machine file placed with File › Place comes in as one group named
  after the file, with its whole name (words that are also stitch types
  too, like "Red Cross Logo"); renamed and copied groups keep theirs.
- Agents can place files with `place_file`, and the command line with
  `zigzag convert … --place FILE[@X,Y]` (PES, PEC, DST, EXP, JEF or VP3).
- The Pathfinder has all of Illustrator's operations: Divide, Trim,
  Merge, Crop, Outline and Minus Back join the Shape Modes, in the
  Transform panel and Object › Pathfinder, with Repeat Pathfinder (⌘4).
  Trim and Merge take out stitching hidden under what's sewn later;
  Outline makes running stitch along every edge, sewn once.
- A group selected among other objects is one shape to the Shape Modes,
  results stay in the group their objects were in, and corners stay
  sharp.
- Bundled lettering fonts work offline, including six single-line fonts
  for running stitch; more fonts can be downloaded from the font menu.
- Use artwork as a motif for patterned fills or repeated running stitch.
- Print Worksheet includes a picture of each color stop, thread-chart
  matches, adjustable production times and an optional client proof page.
- Open Recent and Contact Support are available from the menus.
- Trim Before can be set per object; manual routes survive saving and
  reopening, and travel previews stay clear while transforming objects.
- Windows downloads include an installer and Azure-signed executables.

[Full release notes](packaging/releases/0.1.12.md)
· [Downloads](https://github.com/simpsoka/zigzag/releases/tag/v0.1.12)

## 0.1.11 — 2026-11-23

- Layers shows a picture of each layer beside its stitch type, in rows
  laid out as Illustrator's.
- Layers are dragged into groups and out of them, and one group into
  another; Object › Group and Ungroup (⌘G, ⇧⌘G).
- A group with other layers sewn between its own is a row for each run,
  each selected, hidden, locked and opened on its own.
- Added artwork no longer arrives as one group of everything in it.
- A docked panel's bottom edge sets its height, and the Stitch panel
  keeps one height whichever layer is selected.
- VP3 files open, and File › Place takes machine files.
- Agents group what they draw, and can group and ungroup objects.
- On Windows, ZigZag opens without a console window.

[Full release notes](packaging/releases/0.1.11.md)
· [Downloads](https://github.com/simpsoka/zigzag/releases/tag/v0.1.11)

## Previous releases

- [0.1.10](packaging/releases/0.1.10.md): a Setup page in the Agent panel
  to install an assistant and sign in, Antigravity as a third agent, Jump
  Stitches and Smart Guides remembered, the file checker's engine.
- [0.1.9](packaging/releases/0.1.9.md): the agent reviews a design as an
  embroiderer would, chosen trim settings are kept, pull-compensated
  fills, Auto-Hide for the Agent panel, tabs that show their stitches at
  once.
- [0.1.8](packaging/releases/0.1.8.md): sharing to zigzag.diy, opening
  shared designs, an account that syncs machines and palettes, variable
  fonts, queued messages to the agent.

- [0.1.7](packaging/releases/0.1.7.md): chats kept with each design, images
  and slash commands in the prompt, design review, Blend, files opened in
  the running window.
- [0.1.6](packaging/releases/0.1.6.md): satin lettering read stroke by
  stroke with Corners, Break into Columns, Annotate and versions for the
  agent, stitch checks in Issues.
- [0.1.5](packaging/releases/0.1.5.md): Rotate, Curvature, Blob Brush,
  Lasso, Shape Builder, Knife and Eyedropper tools, Layers with the top at
  the top, a movable task bar, interface size.
- [0.1.4](packaging/releases/0.1.4.md): live corner handles, Add Outline,
  Simplify Design, draggable layers, unsaved-changes prompt on quit.

- [0.1.3](packaging/releases/0.1.3.md): machine profiles, in-app updates,
  satin lettering from filled letters, locking and hiding, more hoops.
- [0.1.2](packaging/releases/0.1.2.md): travel routed through fills and
  under later stitching, a Connect slider, and Skitch sewing fixes.
- [0.1.1](packaging/releases/0.1.1.md): faster editing and stitch planning,
  copy/paste and export fixes, and Windows builds through GitHub Actions.
- [0.1.0](packaging/releases/0.1.0.md): initial release.

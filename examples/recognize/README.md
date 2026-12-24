# Trace machine stitches into editable artwork

Open a stitch file (PES, DST, EXP, JEF, VP3…) in ZigZag Studio and choose **Make Editable** in the strip over the canvas. The design's stitches become shapes in the same tab, as one step to undo. The parts that didn't come back as they were sewn are marked: click a marker to read that part another way. Then save the design as an SVG.

It works locally without AI. It uses the needle positions, thread colors and sewing sequence. It reconstructs one plausible drawing. Fonts, original layers, covered edges and the exact Hatch digitizing settings can be ambiguous. A numeral can come back as an editable outline, for instance. A machine file alone cannot establish the original font.

## Try a file from the command line

From the repository root, supply a machine file and a fresh SVG path. The second command compares the saved SVG with the same input. Run it again after editing the SVG to see what changed.

```sh
cargo run --profile trial --example recognize -- design.pes -o traced.svg
cargo run --profile trial --example recognize -- design.pes --compare traced.svg
```

The example refuses to overwrite an existing file. For a reproducible test without a personal design, use the included geometry sheet. Only the machine export is passed to the tracer.

```sh
cargo run --profile trial --bin zigzag -- convert examples/recognize/geometry.svg -o target/sheet.pes
cargo run --profile trial --example recognize -- target/sheet.pes -o target/sheet-traced.svg
cargo run --profile trial --example recognize -- target/sheet.pes --compare target/sheet-traced.svg
cargo test -p zigzag-core --lib stitch_trace
cargo test --features gui --bin zigzag-studio convert_review
```

## What comes back

* Every reading is sewn and compared with the file's stitches, and the closest is kept. What still sews differently is marked to look over: another shape or direction, a gap between columns, three or more thread cuts the file doesn't have, or twice its stitches.
* A running line can become a simple stroke. One sewn there and back, or as triple stitch, becomes a line with that many passes. Repeated alternating movements suggest satin. Parallel rows supply an estimate of fill angle, row spacing and stitch length.
* A satin's stitches are followed back and forth to find its columns: where each begins and breaks off, and which way its stitches lie. An outline sewn in satin is kept where it lies and breaks the same way. Otherwise each column comes back as its two edges, with a rung wherever its stitches turn, in one group. It's drawn with few rungs first, and with more only where the stitches would lie another way.
* For a dense region, the tracer expands the sewn segments into a band, contracts the band to suppress isolated travel, then samples and smooths the boundary. It keeps separate islands and substantial holes.
* The tracer tries circles, ellipses and rectangles, including squares, rotated shapes and rounded corners. A circular satin rim can become one stroked circle with adjustable width.
* Other dense shapes use the fewest anchors among the tested Bézier fits that pass a boundary check in both directions. Sampled error must stay within 0.25 mm maximum and 0.1 mm RMS **against the smoothed boundary**. The original artwork may differ. Primitives and running lines use separate tolerances.
* A run with insufficient evidence stays manual. If none can be reconstructed the original is left alone. A run that makes no sense alone is read along with the next one in its thread, if together they make a shape that covers both. Neighboring shapes in one run can still be combined, such as satins sewn very close together. It can also smooth away small gaps, holes below 0.6 mm² and sharp tips. Runs over 50,000 points or containing a step longer than 25 mm stay manual. Complex files may take time in Studio.

## Small comparison on machine exports

Six published Hatch PES examples from Daniel K. Schneider's [Emoji Embroidery Project](https://edutechwiki.unige.ch/fr/le) and one ZigZag test sheet. The inputs for tracing were PES files only. The assisted rows are individual edits by an AI assistant after inspecting the stitches. There is no built-in AI step. The assisted rows were measured with an earlier version of the tracer, which counted needle points slightly differently. This sample demonstrates feasibility and failure cases, with no claim about the success rate on other designs.

| PES design | Input points | Editable | Manual | Anchors¹ | New stitches | Footprint² | Top color² |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| [Medal](https://tecfa.unige.ch/guides/embroid/emoji/AAA_EMOJIS/activities/award-medal/) | 3,394 | 10 | 0 | 74 | 3,313 | 98.44% | 96.08% |
| [Drum](https://arbores.tech/e/e/objects/musical-instrument/) | 5,636 | 17 | 0 | 509 | 5,083 | 98.99% | 95.86% |
| Drum, assisted | 5,623 | 14 | 0 | 104 | 5,227 | 98.78% | 95.26% |
| [Maple leaf](https://arbores.tech/e/e/animals_nature/plant-other/) | 3,482 | 6 | 1 | 1,130 | 3,166 | 98.80% | 97.18% |
| Maple leaf, assisted | 3,483 | 7 | 0 | 94 | 2,923 | 95.21% | 85.25% |
| French flag | 3,077 | 3 | 0 | 19 | 3,366 | 99.10% | 98.86% |
| Red heart | 2,941 | 3 | 0 | 21 | 2,445 | 98.69% | 98.24% |
| Balloon, light | 1,031 | 1 | 2 | 148 | 1,597 | 90.96% | 90.89% |
| [Geometry sheet](geometry.svg) | 4,490 | 8 | 0 | 42 | 4,490 | 97.89% | 97.89% |

¹ Counts include manual points and ZigZag's editable anchors for primitives. A shared fill and stroke count separately in the engine. On the geometry sheet seven objects came back as native SVG primitives. The notched object stayed a path. The test checks bounding corners within 0.35 mm, then enlarges the circle by 25%, saves and reopens the document, and verifies the stitch count increases.

² Compare centered plans on a 0.1 mm grid with simulated 0.4 mm thread. Ignore jumps. Divide the area covered by both plans by their combined area, counting overlap once in the denominator. Top color uses the same denominator but only counts cells with matching visible thread color. Retained manual paths contribute to both numbers. A high score can still hide bad joins, incorrect object boundaries or excess density. Review the Issues list and test on scrap before production. No physical sew-out was tested.

## Where AI helped

**Drum.** The automatic trace fused the two sticks when this was tried. (It now draws each as a satin of its own.) Their satin sequences, separated by a walk to the next stick, suggested a split. The assisted version makes them independently movable and fits four identical rounded rectangles to the pink lugs. Changing the rim and stick satin spacing to 0.48 mm cleared two thread pileup notes in this plan. This improved editability at almost the same footprint.

**Maple leaf.** Automatic tracing left the border as manual stitches. The assisted drawing uses a shared perimeter for the orange fill and brown outline, with five separate curved veins. This removed the manual path, but changed the thread coverage and simplified the vein stitching. The automatic version is a closer visual match.

**Recommendation.** Use deterministic fits first. Offer AI suggestions for ambiguous joins, repeated parts, shared outlines and partially hidden shapes. Compare each proposal after replanning, flag visible differences, and let the designer choose. Track manual points, editable object count, color differences and stitch warnings alongside overlap. The balloon's stitch count change illustrates why overlap alone is insufficient.

## Related work

* [Hatch machine file recognition](https://hatch.embroideryhelp.net/v4/en/OnlineHelp/Setup/assets/Machine_file_recognition.htm) documents its recognition of outlines and stitch parameters, including manual fallback and the effect of pull compensation.
* [StitchFoundry](https://github.com/StitchFoundry/StitchFoundry/blob/main/docs/embroidery.md) describes inferring satin rails from alternating needle motion and tatami boundaries from rows. It also describes underlay becoming separate objects.
* [Boldbobbin](https://docs.boldbobbin.com/how-to/make-a-machine-file-editable/) offers an object preview with uncertain areas to inspect, and retains the original stitches.
* [DRAWings](https://drawstitch.com/Products/All_features/) describes converting selected areas or a whole stitch design into editable vectors.
* [Vitruvion](https://arxiv.org/abs/2109.14124) studies learned geometric primitives and constraints for CAD sketches. The relevant idea here is suggesting constraints such as equal radii. Applying it to machine embroidery would require separate evaluation.

These references describe approaches and workflows. The comparison above measures ZigZag alone.

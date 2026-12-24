# Command line and SVG layer names

## Commands

The Mac app has the command line inside it: see
[Development](development.md#mac-app) to run it from anywhere. On Windows it's
`zigzag-cli`.

```sh
zigzag convert logo.svg -o logo.pes -o logo.jef -o preview.png -o sheet.html [--fabric thin-cap] [--hat]
zigzag convert old.dst -o old.pes             # machine files convert too
zigzag convert logo.svg --all -o out/         # every machine format, README.txt, worksheet and preview.png into out/
zigzag convert logo.svg --all -o logo.zip     # the same in a zip (--no-extras: machine files and README only)
zigzag convert logo.svg --sizes 100x100,130x180 -o sizes.zip   # the design made to fill each hoop, in every format (--size-format pes: only one)
zigzag convert logo.png -o logo.pes           # PNG, JPEG, WebP… logos are traced first
zigzag info logo.svg                     # stats + checks
zigzag fabrics                           # list presets
zigzag convert logo.svg -o logo.exp --machine melco-summit   # that machine's hoop and shortest stitch
zigzag convert logo.svg -o logo.dst --min-stitch 0.4 --lock triangle:0.5:3
zigzag convert logo.svg -o logo.exp --set "pc=0.3 ul=center"   # stitch settings (here pull compensation and satin underlay) for every object that doesn't set its own
zigzag machines                          # list machines
zigzag convert logo.svg -o logo.exp --objects   # and logo.exp.objects.json: which object each stitch is for
zigzag convert frame.pes --place name.dst@0,25 --place heart.vp3 -o combined.pes   # place other files in it: machine files at their size, centered or at X,Y mm
zigzag skitch info | status              # needs --features ble
zigzag skitch send logo.svg --trace
zigzag wlan find                         # Brother / Baby Lock machines with Wireless LAN on this network
zigzag wlan find --wait 600              # keep looking up to 10 minutes: one just switched on can take that long to join
zigzag wlan send logo.svg --to 192.168.1.50   # as PES (or send a .pes/.dst as it is)
zigzag usb list                          # Brother / Baby Lock machines plugged in by USB cable
zigzag usb send logo.svg --eject         # in its machine's format, to the one machine plugged in
```

## Illustrator workflow

Export with *File → Export → Export As → SVG* (Styling: Presentation Attributes,
Object IDs: Layer Names). Outline text, or it falls back to system fonts.
Opening the ZigZag-saved SVG back in Illustrator keeps the settings in the
layer names.

Name layers or objects to set their stitching. Illustrator's `_x3D_`-style
escapes are decoded, and group settings apply to everything inside the group.

| Token | Meaning |
|---|---|
| `fill` `satin` `run` `skip` | stitch type |
| `a=45` | fill angle (degrees) |
| `s=0.3` | row / zigzag spacing (mm) |
| `l=3` | max stitch length (mm) |
| `stagger=4` | fill rows per needle pattern (1–8) |
| `random=75` | repeatable variation of fill needle positions (0–100%) |
| `feather=1.5` | maximum variation at fill row ends (0–5 mm) |
| `featherside=both` | edges to feather along the fill direction (`start`, `end`, `both`) |
| `featherposition=inside` | shorten rows inside the outline (`inside`, default) or extend tips beyond it (`outside`) |
| `pc=0.2` | pull compensation (mm per side) |
| `w=3` | satin width (mm) |
| `border` | satin along a filled shape's outline instead of across it |
| `u=0` | underlay off |
| `ul=center+contour+zigzag` | satin underlay passes (`ul=none`) |
| `fu=walk+rows` | fill underlay passes: an edge walk, rows or both (`fu=none`; the fabric decides unless set) |
| `ss=0` | short stitches off |
| `r=3` | running passes (3 = bean) |
| `contour` `blanket` `couching` `applique` `manual` | the other stitch types |
| `follow=circle` | what a contour's rows go round: the outline (`shape`) or circles (`circle`); unset, circles for a spiral |
| `spiral` | a contour wound as a spiral instead of rings |
| `rows=flexible` | a contour's rows as smaller copies of the outline, instead of evenly spaced (`even`) |
| `rings=cut` | each of a contour's rings tied off and cut, or a stitch sewn from one to the next (`sewn`); unset, sewn where they're close |
| `open=1` | a contour that leaves what's beneath it whole with rows as near as 0.5 mm; unset, only past 1.5 mm |
| `bends=sharp` | how a contour's even rows go past a corner into the shape: in a curve (`round`) or with a corner (`sharp`); unset, round where it's sharper than square |
| `joinat=0.25` | the point of the outline (0–1 along it) a contour's rings are joined nearest; unset, wherever they're close |
| `middle=12:-4` | what a contour's circles go round, mm from the element's own origin; unset, the middle of the shape |
| `seq=zigzag` | how a couched fill's yarn is laid: `spiral` (default) or `zigzag` rows |
| `from=center` | where a contour's spiral starts: `center` (default) or `edge`. Where a couched fill starts: `edge` (default) or `center` for a spiral; `auto` (default), `tl`, `tr`, `bl` or `br` for zigzag |
| `ends=start` | where its yarn ends: `opposite` its start (default) or back at the `start` |
| `split=7` | satin auto-split length (mm); `split=0` off |
| `splitrandom=25` | how much where those stitches are split varies (%; 0 by default, a regular stagger) |
| `needles=pattern` | a fill with a pattern's texture: needle points only on the pattern, and where a stitch would be longer than its length (`all` by default) |
| `t=e8a33c` | thread color override |
| `o=2` | sewing order |
| `inherit=0` | takes no settings from its groups, only its own (`stroke.inherit=0` for the stroke of an object that also has a fill); ZigZag writes it where something a group gives is turned off on one object |
| `stroke.…` | applies only to the stroke of an object that also has a fill, e.g. `stroke.run` (the object's other settings are its fill's) |

Example layer names: `logo fill a=45 s=0.35`, `title satin`, `outline stroke.satin stroke.w=1.5`.
